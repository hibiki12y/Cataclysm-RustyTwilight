//! The two lists share their selection logic. Only the final physical id and
//! quantity enter the action history, independent of filtering and scrolling.

use anyhow::{bail, ensure, Context, Result};
use crt_core::crafting::{GunMaintenance, GunService, ItemWork};
use crt_core::{Action, ItemInstance, Outcome, Side, World};
use serde::{Deserialize, Serialize};

use super::{direction_for_key, interrupt::Task, rest::Look, step_key, Mode, Session};
use crate::view::names::label;

mod comparison;
mod multidrop;
pub(crate) use multidrop::DropRest;
pub(super) mod pickup;
pub(crate) use pickup::PickupRest;
pub(crate) use pickup::{Answer, GearChoice, PickupRow, Tie, PAGE as PICKUP_PAGE};
pub(super) mod selector;
pub(crate) use selector::Rating;
pub(crate) mod stacks;
pub(super) use selector::{matches_filter, matches_visible_type};

#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Sort {
    #[default]
    Id,
    Name,
    Weight,
    Volume,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum PowerMode {
    Charge,
    Discharge,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct MaintenanceMenu {
    pub method: GunMaintenance,
    pub offset: usize,
}

fn requirements(service: &GunService) -> usize {
    let req = &service.requirements;
    service.skills.len()
        + req.components.iter().map(Vec::len).sum::<usize>()
        + req.tools.iter().map(Vec::len).sum::<usize>()
        + req.qualities.iter().map(Vec::len).sum::<usize>()
}

#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ItemMenu {
    /// An explicit BN command keeps its intent when the list is filtered or saved.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    selector: Option<selector::Selector>,
    /// BN's Tab toggles between moving by item and by category.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub(crate) by_category: bool,
    /// BN pickup from a particular square, independent of the text filter.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pickup_at: Option<crt_core::Point>,
    /// Explicit scenario pickup. Numeric ids in older replays still use
    /// the ordinary nearby list, which never has a pending selection.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) pickup: Option<pickup::PickupMenu>,
    /// The marks of a scenario's drop list. Old saves and replays without
    /// them still drop the one selected item.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) drop: Option<multidrop::DropMenu>,
    /// The marks of the comparison list.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) compare: Option<comparison::CompareMenu>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub maintenance: Option<MaintenanceMenu>,
    /// The list is now restricted to actual parts on the wielded gun.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub gun_mods: bool,
    pub sort: Sort,
    pub filter: String,
    /// Stashed before `/` edits a filter so Esc restores the previous filter.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    previous_filter: Option<String>,
    /// Stashed selected item id before `/` edits a filter.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    previous_id: Option<u64>,
    pub editing: bool,
    pub id: Option<u64>,
    // Moving the cursor selects a row, typing starts a fresh item number.
    typing_id: bool,
    pub count: Option<u16>,
    pub aiming: bool,
    /// The next direction (or . underfoot) drops part of a counted pack.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    split_drop: bool,
    /// The selected robot is waiting for a deployment direction.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub deploying: bool,
    /// The selected food has warnings and waits for the answer to eat it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub confirm_meal: bool,
    /// The question of `confirm_meal` has Yes chosen. BN's `query_yn` starts on
    /// No, so a loaded game does too.
    #[serde(skip)]
    pub(crate) chose_yes: bool,
    /// The list mode still identifies the source. The cursor now selects a destination.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pour_from: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub power: Option<PowerMode>,
    /// An empty amount means all available charge or space. Zero is an unfinished input.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub amount: Option<u32>,
    /// The next key is an item letter.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub letter: Option<super::letters::LetterPrompt>,
    /// Persist the action key only. Recompute its script and physical id on resume.
    #[cfg(feature = "lua")]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub callback_key: Option<char>,
}

/// Whether `!` must ask first: the meal can be eaten and has warnings.
pub(crate) fn asks_before_eating(world: &World, id: u64) -> bool {
    world.consume_cost(id).is_some()
        && world
            .meal_preview(id)
            .is_some_and(|meal| !meal.warnings.is_empty())
}

/// A single drop would leave no space for some of the remaining gear.
pub(crate) fn drop_needs_review(world: &World, it: ItemInstance) -> bool {
    world.drop_cost(it.id, it.count) == Err(Outcome::NoStorage)
}

/// BN `Character::takeoff`: ask before putting a worn item on the ground.
/// A loaded bag can come off with the things the remaining pockets cannot hold.
pub(crate) fn asks_before_undressing(world: &World, id: u64) -> bool {
    world.instance(id).is_some_and(|it| {
        it.equipped
            && world.worn_armor_ids().any(|worn| worn == id)
            && world.dress_change(id) == Outcome::NoStorage
            && world.can_plan_drop(id)
    })
}

impl ItemMenu {
    /// Ask about one item and wait for the answer, with No chosen.
    fn ask_about(&mut self, id: u64) {
        self.id = Some(id);
        self.typing_id = false;
        self.confirm_meal = true;
        self.chose_yes = false;
    }

    pub(crate) fn editing_selector(&self) -> bool {
        (self.selector.is_some() || self.pickup.is_some()) && self.editing
    }

    fn filter_char(&self, ch: char) -> bool {
        if self.selector.is_some() || self.pickup.is_some() {
            !crate::view::screen::unprintable(ch)
        } else {
            ch == ' ' || ch.is_ascii_graphic()
        }
    }

    /// Left is a direction only after entering a prompt. Selecting an
    /// item and pressing Left must never activate it.
    pub(crate) fn item_left_arrow(&self) -> Option<char> {
        (self.aiming || self.deploying || self.maintenance.is_some()).then_some('a')
    }

    pub fn valid(&self, mode: Mode) -> bool {
        if !mode.item_list() {
            return *self == Self::default();
        }
        let prompts = [
            self.deploying,
            self.confirm_meal,
            self.maintenance.is_some(),
        ];
        prompts.into_iter().filter(|&open| open).count() <= 1
            && self.selector.map_or(true, |s| s.valid(self, mode))
            && (self.drop.is_none() && self.compare.is_none() || self.selector.is_some())
            && (!self.by_category || self.selector.is_some())
            && (self.pickup_at.is_none() || mode == Mode::Nearby)
            && self
                .pickup
                .as_ref()
                .map_or(true, |pick| pick.valid(self, mode))
            && (!prompts.contains(&true)
                || (!self.gun_mods
                    && self.id.is_some()
                    && !self.typing_id
                    && self.count.is_none()
                    && !self.editing
                    && !self.aiming
                    && self.power.is_none()
                    && self.pour_from.is_none()))
            && (!self.gun_mods
                || (mode == Mode::Carried
                    && !self.editing
                    && !self.aiming
                    && self.count.is_none()
                    && self.power.is_none()
                    && self.pour_from.is_none()
                    && self.filter.is_empty()
                    && self.sort == Sort::Id))
            && (self.letter.is_none()
                || (!self.editing && !self.aiming && !self.gun_mods && self.pour_from.is_none()))
            && self.filter.len() <= 64
            && self.filter.chars().all(|ch| self.filter_char(ch))
            && self.previous_filter.as_deref().map_or(true, |filter| {
                self.editing
                    && self.pickup.is_none()
                    && filter.len() <= 64
                    && filter.chars().all(|ch| self.filter_char(ch))
            })
            && self
                .previous_id
                .map_or(true, |_| self.editing && self.pickup.is_none())
            && (mode == Mode::Carried || (!self.aiming && self.count.is_none()))
            && (!self.split_drop || self.aiming && self.count.is_some() && self.selector.is_none())
            && !(self.editing && self.aiming)
            && (self.pour_from.is_none()
                || (self.pour_from != Some(0) && !self.aiming && self.count.is_none()))
            && match self.power {
                None => self.amount.is_none(),
                Some(_) => {
                    mode == Mode::Carried
                        && self.id.is_some()
                        && !self.typing_id
                        && !self.editing
                        && !self.aiming
                        && self.count.is_none()
                        && self.pour_from.is_none()
                }
            }
    }

    fn on_list(&self, world: &World, mode: Mode, it: ItemInstance) -> bool {
        match it.position {
            None => mode == Mode::Carried,
            Some(pos) => {
                mode == Mode::Nearby
                    && self.pickup_at.map_or(true, |at| at == pos)
                    && world.can_pick_up_at(pos)
            }
        }
    }

    /// The source must still be on the original list after replaying a checkpoint.
    pub fn valid_source(&self, world: &World, mode: Mode) -> bool {
        if self.selector.is_some_and(|s| !s.valid_source(self, world)) {
            return false;
        }
        if let Some(pick) = &self.pickup {
            return pick.valid(self, mode) && pick.valid_source(self, world);
        }
        if self.pickup_at.is_some_and(|at| {
            mode != Mode::Nearby
                || world.is_riding()
                || world.mutation_powered("SHELL2")
                || !world.can_pick_up_at(at)
                || world.ground_instances_at(at).next().is_none()
        }) {
            return false;
        }
        #[cfg(feature = "lua")]
        if self.callback_key.is_some() {
            return self.pending_callback(world, mode).is_some();
        }
        if self.confirm_meal {
            return self.id.is_some_and(|id| {
                self.index(&self.rows(world, mode)).is_some()
                    && (asks_before_eating(world, id) || asks_before_undressing(world, id))
            });
        }
        if self.deploying {
            return self.id.is_some_and(|id| {
                self.index(&self.rows(world, mode)).is_some()
                    && world.robot_deployment(id).is_some_and(|p| !p.random)
            });
        }
        if let Some(menu) = &self.maintenance {
            return self.id.is_some_and(|id| {
                self.index(&self.rows(world, mode)).is_some()
                    && world
                        .gun_maintenance_options(id)
                        .iter()
                        .any(|(m, s)| menu.method == *m && menu.offset < requirements(s).max(1))
            });
        }
        if self.gun_mods {
            return mode == Mode::Carried
                && world.gun_mods_enabled()
                && world
                    .weapon_instance()
                    .is_some_and(|id| world.gun_mods(id).next().is_some());
        }
        if self.power.is_some() {
            return mode == Mode::Carried
                && world.survivor().is_some()
                && self.id.is_some_and(|id| world.battery(id).is_some())
                && self.index(&self.rows(world, mode)).is_some();
        }
        let Some(from) = self.pour_from else {
            return true;
        };
        world.survivor().is_some()
            && world.contents(from).is_some()
            && world
                .instance(from)
                .is_some_and(|it| self.on_list(world, mode, it))
    }

    /// Live drops, replay and a pending Lua question must name the same units.
    fn drop_action(&self, world: &World, it: ItemInstance, key: char) -> Option<Action> {
        let position = if self.aiming && !(self.split_drop && key == '.') {
            world.player().neighbor(direction_for_key(key)?)?
        } else {
            world.player()
        };
        let id = it.id;
        let count = self.count.unwrap_or(it.count);
        Some(if self.split_drop {
            Action::DropCharges {
                id,
                count,
                position,
            }
        } else {
            Action::Drop {
                id,
                count,
                position,
            }
        })
    }

    #[cfg(feature = "lua")]
    pub fn pending_callback(&self, world: &World, mode: Mode) -> Option<(Action, String, bool)> {
        let key = self.callback_key?;
        if self.gun_mods
            || self.deploying
            || self.confirm_meal
            || self.maintenance.is_some()
            || !mode.item_list()
            || self.pour_from.is_some()
            || self.editing
            || self.power.is_some()
        {
            return None;
        }
        let rows = self.rows(world, mode);
        let it = match self.index(&rows) {
            Some(index) => rows[index],
            None => self.named_cargo(world, mode)?,
        };
        let action = match (mode, self.aiming, key) {
            (Mode::Nearby, false, '.') => Action::Pickup(it.id),
            (Mode::Nearby, false, key) => {
                Action::EquipPickup(it.id, pickup::recorded_gear(world, key)?)
            }
            (Mode::Carried, false, 'e') => Action::ToggleInstance(it.id),
            (Mode::Carried, false, 'x') => Action::Wield(it.id),
            (Mode::Carried, false, '&') => Action::Wear(it.id),
            (Mode::Carried, aiming, key) if aiming || key == '.' => {
                self.drop_action(world, it, key)?
            }
            _ => return None,
        };
        let (q, yes) = world.lua_item_question(action).ok()??;
        Some((action, q, yes))
    }

    /// Every physical item of the list.
    fn copies(&self, world: &World, mode: Mode) -> Vec<ItemInstance> {
        if mode == Mode::Nearby && self.pickup.is_some() {
            return self
                .pickup_rows(world)
                .into_iter()
                .map(|row| row.item)
                .collect();
        }
        if self.gun_mods {
            return world
                .weapon_instance()
                .into_iter()
                .flat_map(|gun| world.gun_mods(gun))
                .map(|(id, kind)| ItemInstance {
                    id,
                    kind,
                    equipped: true,
                    position: None,
                    count: 1,
                })
                .collect();
        }
        let matches_filter = |kind| {
            world
                .item_id(kind)
                .to_ascii_lowercase()
                .contains(&self.filter)
                || world
                    .item_definition(kind)
                    .is_some_and(|def| def.name.to_ascii_lowercase().contains(&self.filter))
        };
        let source: Box<dyn Iterator<Item = ItemInstance> + '_> = if self.compare.is_some() {
            Box::new(comparison::candidates(world).into_iter())
        } else if matches!(
            self.selector,
            Some(selector::Selector::Apply | selector::Selector::Wield)
        ) {
            Box::new(world.instances().chain(world.cargo_in_reach()))
        } else {
            Box::new(world.instances())
        };
        let targets = self.selector.and_then(|selector| selector.targets(world));
        let mut items: Vec<_> = source
            .filter(|it| {
                let available = if let Some(from) = self.pour_from {
                    // Ground and carried targets share one list. Keep compatible
                    // containers that cannot fit another charge so we can say why.
                    it.id != from
                        && matches!(
                            world.pour_preview(from, it.id),
                            Outcome::Poured(_)
                                | Outcome::TooHeavy
                                | Outcome::NoStorage
                                | Outcome::HandsBusy
                                | Outcome::ContainerFull
                        )
                } else if let Some(targets) = &targets {
                    targets.contains(&it.id)
                } else if let Some(selector) = self.selector {
                    selector.accepts(world, *it)
                        || self.drop.is_some() && world.can_plan_drop(it.id)
                } else {
                    self.on_list(world, mode, *it)
                };
                if !available || self.filter.is_empty() {
                    return available;
                }
                if self.selector.is_some() {
                    return selector::matches_filter(world, *it, &self.filter);
                }
                matches_filter(it.kind)
                    || label(world, it.id)
                        .is_some_and(|name| name.to_ascii_lowercase().contains(&self.filter))
                    || world
                        .contents(it.id)
                        .is_some_and(|stack| matches_filter(stack.kind))
            })
            .collect();
        match self.sort {
            Sort::Id => {}
            Sort::Name => {
                let plain = |it: &ItemInstance| Some(world.item_definition(it.kind)?.name.clone());
                items.sort_by_cached_key(|it| label(world, it.id).or_else(|| plain(it)));
            }
            Sort::Weight => items.sort_by_key(|it| std::cmp::Reverse(world.dimensions(*it).0)),
            Sort::Volume => items.sort_by_key(|it| std::cmp::Reverse(world.dimensions(*it).1)),
        }
        if self.selector.is_some() {
            // Each BN source column keeps its own order, and the bag its
            // categories. Tab only lets the cursor skip from one to the next.
            items.sort_by_cached_key(|it| selector::group(world, *it));
        }
        items
    }

    /// A command of the ground list can also name a piece of cargo in reach,
    /// which only the lists of BN show.
    fn named_cargo(&self, world: &World, mode: Mode) -> Option<ItemInstance> {
        let id = self.id.filter(|_| mode == Mode::Nearby)?;
        world
            .cargo_item(id)
            .filter(|_| world.reach_square(id).is_some())
    }

    pub fn index(&self, rows: &[ItemInstance]) -> Option<usize> {
        match self.id {
            None => (!rows.is_empty()).then_some(0),
            Some(id) => rows.iter().position(|it| it.id == id),
        }
    }
}

impl Session<'_> {
    /// Finished missions keep the battery meters available for inspection.
    pub fn battery_controls_enabled(&self) -> bool {
        self.mission.survival && !self.mission.phase.finished()
    }

    fn power_key(&mut self, mode: PowerMode, key: char) -> Result<()> {
        match key {
            '0'..='9' => {
                let value = self
                    .menu
                    .amount
                    .unwrap_or(0)
                    .checked_mul(10)
                    .and_then(|n| n.checked_add(key as u32 - '0' as u32))
                    .context("battery amount too large")?;
                self.menu.amount = Some(value);
            }
            '\u{8}' => {
                self.menu.amount = self.menu.amount.map(|n| n / 10).filter(|&n| n > 0);
            }
            '.' => {
                let id = self.menu.id.context("select a battery")?;
                let amount = self.menu.amount.unwrap_or(u32::MAX);
                ensure!(amount > 0, "enter a positive battery amount");
                self.act(
                    key,
                    match mode {
                        PowerMode::Charge => Action::Charge { id, amount },
                        PowerMode::Discharge => Action::Discharge { id, amount },
                    },
                );
            }
            _ => bail!("enter a battery amount or confirm with ."),
        }
        Ok(())
    }

    pub fn cancel(&mut self) {
        self.reset_controls();
        self.finish_inactive_peek();
    }

    /// A switch between LOOK and its nearby list keeps the same viewpoint.
    pub(super) fn reset_controls(&mut self) {
        self.map_travel.put_away();
        self.overmap_search = None;
        self.public_overmap_center = None;
        self.stair_push = None;
        self.stair_one_way = None;
        self.theft = None;
        self.mode = Mode::Move;
        self.sleeping = false;
        self.alarm_menu = false;
        self.treat_disinfect = false;
        self.combat_page = 0;
        self.crafting = Default::default();
        self.homestead = Default::default();
        self.community = Default::default();
        self.mobility = Default::default();
        self.vehicle = Default::default();
        self.powers = Default::default();
        self.tactics = Default::default();
        self.character_page = 0;
        self.character_offset = 0;
        self.aim = None;
        self.menu = ItemMenu::default();
        self.notice = None;
    }

    pub(super) fn request_item(&mut self, key: char, action: Action) -> Result<()> {
        #[cfg(feature = "lua")]
        if self.mission.world.lua_item_question(action)?.is_some() {
            self.menu.callback_key = Some(key);
            return Ok(());
        }
        self.act(key, action);
        Ok(())
    }

    fn maintenance_key(&mut self, mut menu: MaintenanceMenu, key: char) -> Result<()> {
        let id = self.menu.id.context("missing maintenance target")?;
        let options = self.mission.world.gun_maintenance_options(id);
        let index = options
            .iter()
            .position(|(m, _)| *m == menu.method)
            .context("gun fault changed")?;
        let count = options.len();
        match key {
            'l' => {
                self.menu.maintenance = None;
                return Ok(());
            }
            'a' | 'd' => {
                let n = requirements(options[index].1).max(1);
                menu.offset = (menu.offset + if key == 'a' { n - 1 } else { 1 }) % n;
            }
            'w' | 'k' | 's' | 'j' | '1'..='9' => {
                let next = match key {
                    'w' | 'k' => (index + count - 1) % count,
                    's' | 'j' => (index + 1) % count,
                    _ => (key as u8 - b'1') as usize,
                };
                let listed = options.get(next).context("select a listed method")?;
                menu.method = listed.0.clone();
                menu.offset = 0;
            }
            '.' => {
                self.mission
                    .item_work(id, ItemWork::Maintain(menu.method))?;
                // Each key is replayed alone, so a later entry is reached
                // from the ninth with the down key.
                let down = "s".repeat(index.saturating_sub(8));
                self.record_item_work(id, &format!("l{}{down}.", index.min(8) + 1));
                return Ok(());
            }
            _ => bail!("choose a maintenance method"),
        }
        self.menu.maintenance = Some(menu);
        Ok(())
    }

    /// Apply a carried `UseRule::Heal` remedy through the shared `use-item`
    /// panel action so replays, checkpoints, and care reports stay uniform.
    pub(super) fn apply_carried_remedy(
        &mut self,
        id: u64,
        slot: usize,
        kind: crt_core::Item,
        part: Option<(char, crt_core::BodyPart)>,
    ) -> Result<()> {
        let world = &self.mission.world;
        ensure!(
            !world.boarded_vehicle().is_some_and(|v| v.speed != 0),
            "brake first"
        );
        if let Some(denial) = world.carried_remedy_denial(id, slot) {
            let msg = crate::view::uses::remedy_denial_message(world, kind, &denial);
            self.notice = Some(super::Notice::Kept(msg));
            return Ok(());
        }
        if let Some((_, body_part)) = part {
            let needs_it = world
                .use_action(id, slot)
                .is_some_and(|(_, action)| world.remedy_parts(&action.rule).contains(&body_part));
            if !needs_it {
                self.notice = Some(super::Notice::Kept(crate::messages::Message::new(
                    crate::view::marks::Tone::Warn,
                    "이 부위는 소독할 필요가 없습니다.",
                    "This part needs no disinfection.",
                )));
                return Ok(());
            }
        }
        let row = super::uses::row_for(id, slot).context("no such item use")?;
        let deed = super::panels::Deed::Act(part.map_or('.', |(k, _)| k));
        self.cancel();
        let step = self.perform(&super::uses::PANEL, row, deed)?;
        debug_assert!(matches!(step, super::panels::Step::Changed));
        Ok(())
    }

    pub(super) fn record_item_work(&mut self, id: u64, keys: &str) {
        let list = if self.mode == Mode::Carried { ';' } else { ',' };
        self.cancel();
        self.legacy_pickup = None;
        self.commands.truncate(self.committed);
        self.commands.push(list);
        self.commands.push_str(&id.to_string());
        self.commands.push_str(keys);
        self.commit_commands();
    }

    fn place_robot(&mut self, id: u64, direction: Option<crt_core::Direction>) -> Result<()> {
        let Some(robot) = self.mission.world.deploy_robot(id, direction)? else {
            self.cancel();
            self.notice = Some(super::Notice::RobotBlocked);
            return Ok(());
        };
        self.mission.clear_work_reports();
        self.mission.last = None;
        if self.mission.world.hp() == 0 {
            self.mission.phase = crate::mission::Phase::Dead;
        }
        let mut keys = String::from("a");
        if let Some(dir) = direction {
            keys.push(step_key(dir));
        }
        self.record_item_work(id, &keys);
        self.announce(super::Notice::RobotDeployed(robot));
        Ok(())
    }

    pub(super) fn item_key(&mut self, key: char) -> Result<()> {
        self.item_key_from(key, super::KeyOrigin::Player)
    }

    pub(super) fn item_key_from(&mut self, key: char, origin: super::KeyOrigin) -> Result<()> {
        if self.menu.pickup.is_some() {
            return self.pickup_key(key);
        }
        if let Some(selector) = self.menu.selector {
            return self.selector_key(selector, key);
        }
        self.item_list_key_from(key.to_ascii_lowercase(), origin)
    }

    fn item_list_key(&mut self, key: char) -> Result<()> {
        self.item_list_key_from(key, super::KeyOrigin::Player)
    }

    fn item_list_key_from(&mut self, key: char, origin: super::KeyOrigin) -> Result<()> {
        let carried = self.mode == Mode::Carried;
        if !self.menu.editing_selector()
            && matches!((self.mode, key), (Mode::Carried, ';') | (Mode::Nearby, ','))
        {
            self.cancel();
            return Ok(());
        }
        #[cfg(feature = "lua")]
        if let Some(original) = self.menu.callback_key {
            let (action, _, yes) = self
                .menu
                .pending_callback(&self.mission.world, self.mode)
                .context("changed Lua equipment prompt")?;
            ensure!(matches!(key, 'y' | 'n'), "answer Y or N");
            if (key == 'y') == yes {
                self.act(original, action);
            } else {
                self.cancel();
            }
            return Ok(());
        }
        if let Some(menu) = self.menu.maintenance.clone() {
            return self.maintenance_key(menu, key);
        }
        if let Some(mode) = self.menu.power {
            return self.power_key(mode, key);
        }
        if self.menu.editing {
            match key {
                '\u{1b}' => {
                    self.menu.editing = false;
                    self.menu.filter = self.menu.previous_filter.take().unwrap_or_default();
                    self.menu.id = self.menu.previous_id.take();
                }
                '.' | '/' if self.menu.selector.is_none() => {
                    self.menu.editing = false;
                    self.menu.previous_filter = None;
                    self.menu.previous_id = None;
                }
                '\n' if self.menu.selector.is_some() => {
                    self.menu.editing = false;
                    self.menu.previous_filter = None;
                    self.menu.previous_id = None;
                }
                '\u{8}' => {
                    self.menu.filter.pop();
                }
                ch if self.menu.filter_char(ch) && self.menu.filter.len() + ch.len_utf8() <= 64 => {
                    self.menu.filter.push(ch)
                }
                _ => bail!("invalid item search"),
            }
            return Ok(());
        }
        let world = &self.mission.world;
        let rows = self.menu.rows(world, self.mode);
        let index = self.menu.index(&rows);
        let selected = || {
            index
                .map(|i| rows[i])
                .context("no matching item in this list")
        };
        if self.menu.confirm_meal {
            // Only Enter eats. A second `!` must not.
            if key == '.' {
                let it = selected()?;
                if asks_before_undressing(world, it.id) {
                    let position = world.player();
                    self.menu.confirm_meal = false;
                    if drop_needs_review(world, it) {
                        return self.preview_bag_drop(it.id);
                    }
                    return self.request_item(
                        key,
                        Action::Drop {
                            id: it.id,
                            count: it.count,
                            position,
                        },
                    );
                }
                self.act(key, Action::ConsumeAnyway(selected()?.id));
            } else {
                self.menu.confirm_meal = false;
            }
            return Ok(());
        }
        if self.menu.deploying {
            let direction = direction_for_key(key).context("expected a robot direction")?;
            return self.place_robot(selected()?.id, Some(direction));
        }
        if self.menu.aiming {
            let action = self
                .menu
                .drop_action(world, selected()?, key)
                .context("expected a drop direction")?;
            return self.request_item(direction_for_key(key).map_or(key, step_key), action);
        }
        if self.menu.gun_mods
            && !matches!(key, 'w' | 'k' | 's' | 'j' | '0'..='9' | '\u{8}' | 'g' | '.')
        {
            bail!("select a fitted part and use G to remove it");
        }
        if !carried && self.menu.pour_from.is_none() {
            match origin {
                super::KeyOrigin::Replay => {
                    if let Some(gear) = pickup::recorded_gear(world, key) {
                        let cargo = self.menu.named_cargo(world, self.mode);
                        let it = cargo.map_or_else(selected, Ok)?;
                        return self.request_item(key, Action::EquipPickup(it.id, gear));
                    }
                }
                super::KeyOrigin::Player if key == '.' && self.mission.asks_at_pickup() => {
                    let item = selected()?;
                    if self.ask_single_pickup(item) {
                        return Ok(());
                    }
                    return self.request_item(key, Action::Pickup(item.id));
                }
                _ => {}
            }
        }
        match (key, self.menu.pour_from) {
            ('=' | '\'', None) if !self.menu.gun_mods && world.item_letters_enabled() => {
                return self.begin_letter(key, selected().ok().map(|it| it.id));
            }
            ('g' | '.', None) if self.menu.gun_mods => {
                self.act('g', Action::RemoveGunMod(selected()?.id));
            }
            ('h' | 'n', None)
                if carried
                    && world.advanced_gun_mods_enabled()
                    && !self.mission.phase.finished() =>
            {
                let it = selected()?;
                ensure!(
                    world.map().catalog().gun_mod_stats(it.kind).is_some_and(
                        |part| part.needs_installation_roll(world.burst_fire_enabled())
                    ),
                    "select a difficult gun modification"
                );
                let kit = if key == 'h' {
                    crt_core::GunModKit::Firearm
                } else {
                    crt_core::GunModKit::Gunsmith
                };
                self.act(key, Action::InstallWithKit(it.id, kit));
            }
            ('g', None)
                if carried && world.gun_mods_enabled() && !self.mission.phase.finished() =>
            {
                let it = selected()?;
                if world.weapon_instance() == Some(it.id) {
                    ensure!(
                        world.gun_mods(it.id).next().is_some(),
                        "no fitted gun modifications"
                    );
                    self.menu = ItemMenu {
                        gun_mods: true,
                        ..Default::default()
                    };
                } else {
                    ensure!(
                        world.map().catalog().gun_mod_stats(it.kind).is_some(),
                        "select a carried attachment or the wielded gun"
                    );
                    self.act(key, Action::InstallGunMod(it.id));
                }
            }
            ('w' | 'k' | 's' | 'j', _) => {
                if !rows.is_empty() {
                    let i = match index {
                        None => 0,
                        Some(i) if matches!(key, 'w' | 'k') => (i + rows.len() - 1) % rows.len(),
                        Some(i) => (i + 1) % rows.len(),
                    };
                    self.menu.id = Some(rows[i].id);
                    self.menu.typing_id = false;
                    self.menu.count = None;
                }
            }
            ('t', _) => {
                self.menu.sort = match self.menu.sort {
                    Sort::Id => Sort::Name,
                    Sort::Name => Sort::Weight,
                    Sort::Weight => Sort::Volume,
                    Sort::Volume => Sort::Id,
                };
            }
            ('/', pour_from) => {
                let previous_filter = Some(std::mem::take(&mut self.menu.filter));
                let previous_id = self.menu.id;
                self.menu = ItemMenu {
                    pickup_at: self.menu.pickup_at,
                    selector: self.menu.selector,
                    drop: self.menu.drop.take(),
                    compare: self.menu.compare.take(),
                    by_category: self.menu.by_category,
                    sort: self.menu.sort,
                    pour_from,
                    editing: true,
                    previous_filter,
                    previous_id,
                    ..Default::default()
                };
            }
            ('0'..='9', _) => {
                let digit = u64::from(key as u8 - b'0');
                if let Some(n) = self.menu.count {
                    let n =
                        u16::try_from(u64::from(n) * 10 + digit).context("quantity too large")?;
                    self.menu.count = Some(n);
                } else {
                    let prefix = if self.menu.typing_id {
                        self.menu.id.unwrap_or(0)
                    } else {
                        0
                    };
                    let id = prefix
                        .checked_mul(10)
                        .and_then(|id| id.checked_add(digit))
                        .context("item number too large")?;
                    self.menu.id = Some(id);
                    self.menu.typing_id = true;
                }
            }
            ('\u{8}', _) => {
                if self.menu.count.take().is_none() {
                    self.menu.id = self.menu.id.map(|id| id / 10).filter(|&id| id > 0);
                }
            }
            ('.', Some(from)) => {
                self.act(
                    key,
                    Action::Pour {
                        from,
                        to: selected()?.id,
                    },
                );
            }
            (_, Some(_)) => bail!("select a destination container"),
            ('l', None) if world.gun_maintenance_enabled() && !self.mission.phase.finished() => {
                let shown = selected()?.id;
                let mut id = shown;
                if world.gun_maintenance_options(id).is_empty() {
                    if let Some(gun) = world.gun_to_clean(id) {
                        id = gun;
                    } else if world.gun_cleaner(id) {
                        self.notice = Some(super::Notice::NoGunToClean);
                        return Ok(());
                    }
                }
                let options = world.gun_maintenance_options(id);
                let method = options
                    .iter()
                    .find(|(m, _)| {
                        let task = ItemWork::Maintain(m.clone());
                        world.work_remaining(id, task).is_some()
                    })
                    .or_else(|| options.first())
                    .context("no gun faults to mend")?
                    .0
                    .clone();
                // Another gun than the selected tool may not match the search.
                if id != shown {
                    self.menu.filter.clear();
                }
                self.menu.id = Some(id);
                self.menu.typing_id = false;
                self.menu.count = None;
                self.menu.maintenance = Some(MaintenanceMenu { method, offset: 0 });
            }
            ('b' | 'm' | 'z' | 'y', None)
                if self.mission.recipes().is_some() && !self.mission.phase.finished() =>
            {
                let id = selected()?.id;
                let mut answer = None;
                if key == 'z' {
                    let Some(given) = self.may_dismantle(key, id) else {
                        return Ok(());
                    };
                    answer = given;
                }
                if answer == Some('v') {
                    let list = if self.mode == Mode::Carried { ';' } else { ',' };
                    self.cancel();
                    self.legacy_pickup = None;
                    self.commands.truncate(self.committed);
                    self.commands.push(list);
                    self.commands.push_str(&id.to_string());
                    self.commands.push_str("zv");
                    self.commit_setting();
                    return Ok(());
                }
                let world = &self.mission.world;
                if key == 'b'
                    && world.in_wave(crt_core::gates::SM_MANUALS)
                    && world.martial_manual(id).is_some()
                {
                    self.read_manual(id)?;
                } else if key == 'y' {
                    self.mission.purify_water(id)?;
                } else {
                    let task = match key {
                        'b' => ItemWork::Study,
                        'm' => ItemWork::Repair,
                        _ => ItemWork::Dismantle,
                    };
                    // An imported survivor may read already. BN lets them go on.
                    let world = &self.mission.world;
                    let open = world.elapsed_moves() == 0
                        && world.work_remaining(id, task.clone()).is_some();
                    if task == ItemWork::Study && !open {
                        super::uses::ensure_reading_light(world)?;
                    }
                    let look = Look::new(&self.mission.world);
                    self.mission.item_work(id, task)?;
                    self.ask_about(&look, Task::Item);
                }
                let mut keys = key.to_string();
                keys.extend(answer);
                self.record_item_work(id, &keys);
            }
            ('a', None) if !self.mission.phase.finished() => {
                let it = selected()?;
                if let Some(plan) = world.robot_deployment(it.id) {
                    if plan.random {
                        return self.place_robot(it.id, None);
                    }
                    self.menu.id = Some(it.id);
                    self.menu.typing_id = false;
                    self.menu.count = None;
                    self.menu.deploying = true;
                    return Ok(());
                }
                ensure!(carried, "select a deployable robot");
                let notice = if world.can_blow_dog_whistle(it.id) {
                    let responded = self.mission.world.blow_dog_whistle(it.id)?;
                    super::Notice::DogWhistle { responded }
                } else {
                    self.mission.world.prepare_gas_mask(it.id)?;
                    super::Notice::MaskPrepared { worn: it.equipped }
                };
                self.mission.last = None;
                self.mission.clear_work_reports();
                self.record_item_work(it.id, "a");
                self.announce(notice);
            }
            ('!', None)
                if (world.needs().is_some() || (carried && world.treats_wounds()))
                    && !self.mission.phase.finished() =>
            {
                let id = selected()?.id;
                if carried {
                    if let Some((slot, kind, _)) = world.carried_remedy_use(id) {
                        return self.apply_carried_remedy(id, slot, kind, None);
                    }
                }
                ensure!(
                    world.needs().is_some(),
                    "expected an item selection or the menu key to cancel"
                );
                if asks_before_eating(world, id) {
                    self.menu.ask_about(id);
                    self.menu.count = None;
                } else if world.consume_cost(id).is_some()
                    || world.food(id).is_some()
                    || world
                        .instance(id)
                        .and_then(|it| world.item_definition(it.kind))
                        .is_some_and(|d| d.kind == "COMESTIBLE")
                {
                    self.act(key, Action::Consume(id));
                } else {
                    self.announce(super::Notice::Kept(crate::messages::Message::new(
                        crate::view::marks::Tone::Warn,
                        "먹거나 마실 수 없는 물건입니다.",
                        "That item cannot be eaten or drunk.",
                    )));
                }
            }
            ('@', None) if carried && world.ranged_enabled() => {
                return self.begin_aim(Some(selected()?.id));
            }
            ('c' | 'u', None) if carried && self.battery_controls_enabled() => {
                let id = selected()?.id;
                ensure!(world.battery(id).is_some(), "select a carried battery");
                self.menu.id = Some(id);
                self.menu.typing_id = false;
                self.menu.count = None;
                self.menu.power = Some(if key == 'c' {
                    PowerMode::Charge
                } else {
                    PowerMode::Discharge
                });
            }
            ('f', None) if self.mission.survival => {
                let from = selected()?.id;
                ensure!(world.contents(from).is_some(), "select a filled container");
                self.menu = ItemMenu {
                    pour_from: Some(from),
                    pickup_at: self.menu.pickup_at,
                    sort: self.menu.sort,
                    ..Default::default()
                };
            }
            ('*' | '+' | '-', None) if carried => {
                let it = selected()?;
                // Bind the quantity to the highlighted item before a sort can
                // change which item occupies the implicit first row.
                self.menu.id = Some(it.id);
                let n = self.menu.count.unwrap_or(it.count);
                self.menu.count = Some(match key {
                    '*' => 0,
                    '+' => n.saturating_add(1).clamp(1, it.count),
                    _ => n.saturating_sub(1).clamp(1, it.count),
                });
            }
            // BN marks a favourite in the item menu of the inventory.
            ('o', None) if carried && world.in_wave(crt_core::gates::UI_PICKUP_RULES) => {
                ensure!(!self.mission.phase.finished(), "cannot mark after death");
                let id = selected()?.id;
                super::pickup_rules::toggle_favorite(&mut self.mission.world, id)?;
                self.record_item_work(id, "o");
            }
            ('[' | ']', None)
                if carried && self.mission.survival && !self.mission.phase.finished() =>
            {
                let id = selected()?.id;
                ensure!(
                    world.shield_instance() == Some(id)
                        || world.splints().iter().any(|&(worn, _)| worn == id),
                    "select the shield you are wearing"
                );
                let side = if key == '[' { Side::Left } else { Side::Right };
                self.act(key, Action::SetShieldSide(id, side));
            }
            // BN `w` and `W` for a garment, which `e` puts on or takes off.
            ('x', None) if carried && self.mission.survival => {
                let id = selected()?.id;
                ensure!(
                    world.wield_change(id) != Outcome::Blocked,
                    "item cannot be wielded"
                );
                if matches!(origin, super::KeyOrigin::Player) && self.ask_before_wield(id) {
                    return Ok(());
                }
                self.request_item(key, Action::Wield(id))?;
            }
            ('&', None) if carried && self.mission.survival => {
                let id = selected()?.id;
                if self.tell_wear_denial(id) {
                    return Ok(());
                }
                if self.menu.selector.is_some() && asks_before_undressing(&self.mission.world, id) {
                    self.menu.ask_about(id);
                    return Ok(());
                }
                ensure!(
                    self.mission.world.wear_change(id) != Outcome::Blocked,
                    "item cannot be worn"
                );
                self.request_item(key, Action::Wear(id))?;
            }
            ('e', None) if carried && self.mission.survival => {
                let id = selected()?.id;
                // This key takes a gun on a strap in hand.
                let hands = world.weapon_instance() == Some(id) || world.has_sling(id);
                if !hands && self.tell_wear_denial(id) {
                    return Ok(());
                }
                if !hands
                    && self.menu.selector.is_some()
                    && asks_before_undressing(&self.mission.world, id)
                {
                    self.menu.ask_about(id);
                    return Ok(());
                }
                ensure!(
                    self.mission.world.gear_change(id) != Outcome::Blocked,
                    "item cannot be equipped"
                );
                if matches!(origin, super::KeyOrigin::Player) && self.ask_before_gear(id) {
                    return Ok(());
                }
                self.request_item(key, Action::ToggleInstance(id))?;
            }
            ('.', None) if !carried => self.request_item(key, Action::Pickup(selected()?.id))?,
            // A distinct verb keeps older *1 drops of a whole pack replayable.
            ('p', None) if carried && self.menu.count.is_some() => {
                let it = selected()?;
                let count = self.menu.count.context("missing drop quantity")?;
                ensure!(
                    it.count == 1 && (1..world.drop_units(it)).contains(&count),
                    "invalid drop quantity"
                );
                self.menu.aiming = true;
                self.menu.split_drop = true;
            }
            ('.' | 'd', None) if carried => {
                let it = selected()?;
                let count = self.menu.count.unwrap_or(it.count);
                ensure!((1..=it.count).contains(&count), "invalid drop quantity");
                if key == 'd' {
                    self.menu.aiming = true;
                } else {
                    self.request_item(
                        key,
                        Action::Drop {
                            id: it.id,
                            count,
                            position: world.player(),
                        },
                    )?;
                }
            }
            _ => bail!("expected an item selection or the menu key to cancel"),
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        checkpoint,
        client::{
            tests::{assert_same, checkout, Table},
            Command, Input,
        },
        mission::{Mission, PickupMode},
    };
    use crt_core::Survivor;

    /// What: pressing Esc while editing `/` in the plain Nearby (`,`) or Carried
    /// (`;`) item list cancels only the filter edit, keeps the list open, and
    /// restores the previous filter and selected item id (including across a
    /// mid-edit checkpoint reload), while Esc outside editing still closes the
    /// list and confirming an empty filter clears it.
    /// Why: issue #576 showed Esc closing the entire Nearby list and returning
    /// to the map when cancelling a `/zzz` filter edit.
    /// How: drive a manual-pickup water-kit survival session through `Table`
    /// (`Input::Char`, `Command::Text`, `Input::Enter`, `Input::Esc`) and
    /// verify both saved mid-edit state and a legacy save without
    /// `previous_filter`.
    #[test]
    fn plain_item_list_filter_esc_restores_previous_filter_and_keeps_list_open() {
        let (data, maps) = checkout();
        let mission =
            Mission::water_kit(data, 42, Survivor::new(data), PickupMode::Manual).unwrap();
        let mut game = Session::new(mission);
        let mut table = Table::new(&game);

        // Open plain Nearby list (`,`), filter `bat`, confirm, and select row.
        table.press(Input::Char(','), &mut game);
        assert_eq!(game.mode, Mode::Nearby);
        assert!(game.menu.selector.is_none() && game.menu.pickup.is_none());
        table.press(Input::Char('/'), &mut game);
        table.done(Command::Text { text: "bat".into() }, &mut game);
        table.press(Input::Enter, &mut game);
        assert!(!game.menu.editing);
        assert_eq!(game.menu.filter, "bat");
        let rows = game.menu.rows(&game.mission.world, game.mode);
        assert!(!rows.is_empty());
        table.press(Input::Down, &mut game);
        let chosen = game.menu.id.expect("selected bat id");
        assert!(rows.iter().any(|it| it.id == chosen));

        // Start a non-matching edit, save and reload mid-edit, then press Esc.
        table.press(Input::Char('/'), &mut game);
        table.done(Command::Text { text: "zzz".into() }, &mut game);
        assert!(game.menu.editing);
        assert_eq!(game.menu.filter, "zzz");
        assert!(game.menu.rows(&game.mission.world, game.mode).is_empty());
        let bytes = checkpoint::encode(data, &game).unwrap();
        let mut restored = checkpoint::decode_with_maps(&bytes, data, maps).unwrap();
        assert_same(&game, &restored, "mid-edit nearby filter");

        table.press(Input::Esc, &mut restored);
        assert_eq!(restored.mode, Mode::Nearby);
        assert!(!restored.menu.editing);
        assert_eq!(restored.menu.filter, "bat");
        assert_eq!(restored.menu.id, Some(chosen));
        assert!(restored.commands().is_empty());

        // Confirming an empty edit still clears the filter, and Esc closes the list.
        table.press(Input::Char('/'), &mut restored);
        table.press(Input::Enter, &mut restored);
        assert_eq!(restored.mode, Mode::Nearby);
        assert!(!restored.menu.editing);
        assert!(restored.menu.filter.is_empty());
        table.press(Input::Esc, &mut restored);
        assert_eq!(restored.mode, Mode::Move);

        // Plain Carried list (`;`) follows the same edit/cancel behavior.
        table.press(Input::Char(';'), &mut restored);
        assert_eq!(restored.mode, Mode::Carried);
        table.press(Input::Char('/'), &mut restored);
        table.done(
            Command::Text {
                text: "keep".into(),
            },
            &mut restored,
        );
        table.press(Input::Enter, &mut restored);
        assert_eq!(restored.menu.filter, "keep");
        table.press(Input::Char('/'), &mut restored);
        table.done(Command::Text { text: "zzz".into() }, &mut restored);
        table.press(Input::Esc, &mut restored);
        assert_eq!(restored.mode, Mode::Carried);
        assert!(!restored.menu.editing);
        assert_eq!(restored.menu.filter, "keep");

        // Pre-fix mid-edit checkpoint without previous_filter still reloads and
        // exits only edit mode on Esc.
        restored.menu.editing = true;
        restored.menu.filter = "old".into();
        restored.menu.previous_filter = None;
        restored.menu.previous_id = None;
        let legacy_bytes = checkpoint::encode(data, &restored).unwrap();
        let mut legacy = checkpoint::decode_with_maps(&legacy_bytes, data, maps).unwrap();
        table.press(Input::Esc, &mut legacy);
        assert_eq!(legacy.mode, Mode::Carried);
        assert!(!legacy.menu.editing);
        assert!(legacy.menu.filter.is_empty());
        assert_eq!(legacy.menu.id, None);
    }
}
