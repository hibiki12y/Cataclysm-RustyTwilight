//! Named actions that need more context than one existing session key.
//! The client chooses an action, the session validates its context and the
//! existing controls still record each actual change in the replay history.
pub(super) mod ammo;
mod attack;
pub(super) mod chat;
mod doors;
mod fire;
mod lore;
mod preferences;
mod social;
#[cfg(test)]
mod tests;

pub(super) use ammo::{AMMO, RELOAD, UNLOAD};
pub(super) use attack::ATTACK;
pub(super) use chat::{CHAT, SPEECH_LENGTH};
pub(super) use fire::FIRE;
pub(crate) use preferences::{MapView, ScenarioControls};
pub(super) use social::{FACTIONS, PERKS};

use anyhow::{bail, ensure, Context, Result};
use crt_core::{Action, Direction, EdgeSubject, MonsterAttitude, Outcome, Posture};

use super::{
    panels::{After, Deed, Step},
    step_key, transfer, uses, Mode, PanelDef, PowersPage, Session, TacticsPage,
};
use crate::{
    messages::Message,
    safe_mode,
    view::{
        marks::Tone,
        panels::{ListPanel, PanelRow},
    },
};

impl Session<'_> {
    /// BN leaves running, crouching and prone movement on travel. Record
    /// the same free choice as the movement menu, so replay keeps the pace.
    pub(crate) fn start_walking(&mut self) -> Result<()> {
        if movement_row(&self.mission.world) != 2 {
            self.begin(MOVEMENT.id, 2, Deed::Act('.'))?;
        }
        Ok(())
    }

    /// `game::handle_action` for a key without an action. The browser knows
    /// the keys of its player, so it names the one that nothing answers.
    fn unknown_command(&mut self, key: &str) -> Result<()> {
        let mut letters = key.chars();
        let (Some(ch), None) = (letters.next(), letters.next()) else {
            bail!("not one key");
        };
        ensure!(!crate::view::screen::unprintable(ch), "not a visible key");
        let code = u32::from(ch);
        for (ko, en) in [
            (
                format!("한영키 전환 필요: \"{ch}\" ({code})"),
                format!("Unknown command: \"{ch}\" ({code})"),
            ),
            (
                "입력 ? 현재 상황에 연관된 단축키 설정을 보거나 변경".into(),
                "Press ? at any time to see and edit keybindings relevant to the current context."
                    .into(),
            ),
        ] {
            self.observe_message(Message::new(Tone::Info, &ko, &en));
        }
        Ok(())
    }

    /// Imports and older campaigns use the original map controls. Only E
    /// and a need named item selectors to keep Enter from dropping an item.
    /// A world from Bright Nights also has its pickup window.
    pub(super) fn supports_bn_action(&self, id: &str) -> bool {
        self.mission.scenario_world()
            || self.mission.campaign.is_some() && matches!(id, "eat" | "apply")
            || self.mission.pickup_window()
                && matches!(id, "pickup" | "pickup_manual" | "pickup_all")
    }

    pub(crate) fn scenario_action(&mut self, id: &str) -> Result<()> {
        if let Some(pick) = id.strip_prefix("trade/") {
            return self.trade_pick(pick);
        }
        if let Some(pick) = id.strip_prefix("pickup/") {
            return self.pickup_choice(pick);
        }
        if let Some(pick) = id.strip_prefix("inventory/") {
            return self.inventory_pick(pick);
        }
        if let Some(pick) = id.strip_prefix("construction/") {
            return self.construction_pick(pick);
        }
        if let Some(pick) = id.strip_prefix("recipe/") {
            return self.recipe_pick(pick);
        }
        let world = &self.mission.world;
        ensure!(
            self.supports_bn_action(id)
                && self.mode == Mode::Move
                && !self.mission.phase.finished()
                && !self.start_menu_visible()
                && self.theft.is_none()
                && self.stair_push.is_none()
                && self.stair_one_way.is_none()
                && self.autodriving().is_none()
                && world.arrest_question().is_none()
                && world.animal_work().is_none()
                && world.pet_stash_activity().is_none(),
            "finish the current action first"
        );
        if let Some(key) = id.strip_prefix("unknown/") {
            return self.unknown_command(key);
        }
        ensure!(
            !world.boarded_vehicle().is_some_and(|v| v.speed != 0)
                || matches!(id, "morale" | "safemode" | "control_vehicle")
                || matches!(id, "examine" | "examine_manual") && !world.passenger_only(),
            "brake first"
        );
        match id {
            "inventory" | "wear" | "take_off" | "eat" | "read" | "wield" | "drop" | "throw"
            | "disassemble" | "organize" | "compare" | "reload_item" | "unload" => {
                self.begin_item_action(id)
            }
            "apply" => {
                self.begin_item_action(id)?;
                let world = &self.mission.world;
                if self.menu.rows(world, self.mode).is_empty() && uses::implanted_tools(world) {
                    return self.open_panel(uses::PANEL.id);
                }
                Ok(())
            }
            "pickup_all" => self.begin_pickup_list(None),
            "open" | "open_manual" => self.scenario_door(true, id == "open"),
            "close" | "close_manual" => self.scenario_door(false, id == "close"),
            "examine" | "examine_manual" | "peek" | "pickup" | "pickup_manual" | "listitems"
            | "jump" | "jump_manual" | "drop_adj" => self.begin_interaction(id),
            "bionics" | "mutations" | "cast_spell" => {
                let page = match id {
                    "bionics" => PowersPage::Implants,
                    "cast_spell" => {
                        ensure!(world.magic_enabled(), "no spellcasting");
                        PowersPage::Spells
                    }
                    _ => PowersPage::Mutations,
                };
                self.begin_powers()?;
                self.powers.page = page;
                Ok(())
            }
            "pick_style" => self.begin_tactics_page(TacticsPage::Styles),
            "construct" => self.begin_construction(),
            "morale" => self.open_panel(MORALE.id),
            "open_movement" => {
                self.open_panel(MOVEMENT.id)?;
                self.panel.row = Some(movement_row(&self.mission.world));
                Ok(())
            }
            "sleep" => {
                ensure!(world.needs().is_some(), "sleep unavailable");
                if self.mission.scenario_world() {
                    return self.open_panel("sleep");
                }
                self.begin_rest();
                self.rest_key('z', super::KeyOrigin::Player)
            }
            "apply_wielded" => {
                let weapon = world.weapon_instance().context("empty hands")?;
                self.activate_item(weapon)
            }
            "safemode" => {
                self.perform(&safe_mode::PANEL, 0, Deed::Act(safe_mode::TOGGLE))?;
                Ok(())
            }
            "haul" => {
                ensure!((transfer::PANEL.available)(self), "hauling unavailable");
                self.perform(&transfer::PANEL, 0, Deed::Act('h'))?;
                Ok(())
            }
            "select_fire_mode" => {
                self.begin_aim(None)?;
                let result = self.aim_key('m');
                self.mode = Mode::Move;
                self.aim = None;
                result
            }
            "ignore_enemy" => self.ignore_enemy(false),
            "whitelist_enemy" => self.ignore_enemy(true),
            "auto_travel_mode" => self.toggle_travel(),
            "toggle_manual_combat_mode" => self.toggle_combat(),
            "craft" => self.begin_recipe_browser(),
            "recraft" => self.recraft(),
            "control_vehicle" => self.control_vehicle_action(),
            "autoattack" => self.attack_in_reach(),
            _ => bail!("unknown scenario action"),
        }
    }

    /// Use only targets the player can actually see. Never walk into an
    /// empty square or attack a friendly creature to get at one behind it.
    fn attack_in_reach(&mut self) -> Result<()> {
        let world = &self.mission.world;
        ensure!(
            world.combat_enabled() && world.boarded_vehicle().is_none(),
            "cannot attack"
        );
        // A newer game looks at every square in reach below.
        let straight = if world.reaches_squares() {
            1
        } else {
            world.reach().max(1)
        };
        let mut reach_target = None;
        let mut edge_creatures = None;
        for dir in Direction::ALL {
            // A bump can hit an unseen or friendly occupant. Check the same
            // sight pass as the HUD once, only if a bump is possible.
            if world.scenario_melee_target(dir) {
                let seen = edge_creatures.get_or_insert_with(|| {
                    self.mission
                        .scenario_maps()
                        .map_or_else(Vec::new, |maps| world.visible_edge_creatures(maps))
                });
                if seen.iter().any(|actor| {
                    actor.distance == 1
                        && actor.bearing == Some(dir)
                        && match actor.subject {
                            EdgeSubject::Monster { attitude, .. } => {
                                attitude == MonsterAttitude::Attack
                            }
                            EdgeSubject::Resident(npc) => npc.hostile,
                        }
                }) {
                    return self.key(step_key(dir));
                }
                continue;
            }
            let mut at = world.player();
            for range in 1..=straight {
                let Some(next) = at.neighbor(dir) else { break };
                at = next;
                let Some(cell) = world.map().at(at) else {
                    break;
                };
                let monster = world
                    .monsters()
                    .iter()
                    .find(|m| m.hp > 0 && m.position == at);
                let npc = world.npc_at(at);
                if monster.is_some() || npc.is_some() {
                    if monster.is_some_and(|m| {
                        world.can_see_monster(m)
                            && world.monster_attitude(m) == MonsterAttitude::Attack
                    }) || npc.is_some_and(|n| n.hostile && world.can_see(at))
                    {
                        if range == 1 {
                            return self.key(step_key(dir));
                        }
                        reach_target.get_or_insert(dir);
                    }
                    break;
                }
                if !cell.transparent() || world.map().standing_cost(at).is_none() {
                    break;
                }
            }
        }
        if let Some(dir) = reach_target {
            self.key('/')?;
            return self.key(step_key(dir));
        }
        if self.mission.world.reaches_squares() {
            self.begin_reach()?;
            if self
                .aim
                .is_some_and(|cursor| cursor.at_enemy(&self.mission.world))
            {
                return self.key('.');
            }
            self.cancel();
        }
        if self.safe_mode_stops_step() {
            return Ok(());
        }
        self.key('.')?;
        self.tell(Message::new(
            Tone::Plain,
            "공격 범위 안에 적이 없어 한 턴 기다렸습니다.",
            "No hostile creature in reach. Waiting a turn.",
        ));
        Ok(())
    }
}

fn movement_row(world: &crt_core::World) -> u64 {
    match world.posture() {
        Posture::Standing if world.is_running() => 1,
        Posture::Standing => 2,
        Posture::Crouching => 3,
        Posture::Prone => 4,
    }
}

/// The messages of `avatar::set_movement_mode` between two rows of the menu.
fn movement_words(mech: bool, from: u64, to: u64) -> (&'static str, &'static str) {
    match (mech, from, to) {
        (true, _, 1) => (
            "장비의 다리 서보모터 출력을 최대로 설정합니다.",
            "You set the power of your mech's leg servos to maximum.",
        ),
        (true, _, 2) => (
            "장비의 다리 출력을 빠른 걷기로 설정합니다.",
            "You set your mech's leg power to a loping fast walk.",
        ),
        (true, ..) => (
            "장비의 다리 서보모터 출력을 최저로 설정합니다.",
            "You reduce the power of your mech's leg servos to minimum.",
        ),
        (_, 4, 1) => (
            "바닥에서 일어나 달리기 시작합니다.",
            "You get up from the ground and start running.",
        ),
        (_, 3, 1) => (
            "자리에서 일어나 달리기 시작합니다.",
            "You stand up and start running.",
        ),
        (_, _, 1) => ("달리기 시작합니다.", "You start running."),
        (_, 4, 2) => ("바닥에서 일어납니다.", "You get up from the ground."),
        (_, 3, 2) => ("일어섰습니다.", "You stand up."),
        (_, _, 2) => ("걷기 시작합니다.", "You start walking."),
        (_, 4, 3) => (
            "바닥에서 일어나 몸을 웅크립니다.",
            "You rise from prone to a crouch.",
        ),
        (_, _, 3) => ("웅크려 앉았습니다.", "You start crouching."),
        (_, 3, _) => (
            "웅크린 자세에서 엎드립니다.",
            "You go prone from a crouching position.",
        ),
        _ => ("지면에 엎드립니다.", "You drop to the ground."),
    }
}

pub(super) const MOVEMENT: PanelDef = PanelDef {
    id: "movement-mode",
    key: None,
    label: ("이동 방식", "Movement mode"),
    available: |game| {
        game.mission.scenario_world()
            && !game.mission.phase.finished()
            && game.mission.world.mobility_enabled()
            && game.mission.world.boarded_vehicle().is_none()
    },
    open: |_| Step::Free,
    content: |_, _, lang| {
        let mut list = ListPanel::new(
            MOVEMENT.id,
            lang.text(
                "어떤 이동 방식으로 변경하시겠습니까?",
                "Change to which movement mode?",
            ),
        );
        for (i, (key, ko, en)) in [
            ("r", "달리기", "Run"),
            ("w", "걷기", "Walk"),
            ("c", "앉기", "Crouch"),
            ("p", "엎드리기", "Prone"),
            ("\"", "이동 모드 전환", "Cycle move mode"),
        ]
        .into_iter()
        .enumerate()
        {
            list.rows
                .push(PanelRow::new(i as u64 + 1, [key, lang.text(ko, en)]));
        }
        list.action('.', lang.text("선택", "Select"));
        list
    },
    choose: |game, row, deed| {
        ensure!(*deed == Deed::Act('.'), "choose a movement mode");
        let world = &mut game.mission.world;
        let current = movement_row(world);
        let next = match (row, current) {
            (5, 2) => 1,
            (5, 1) => 3,
            (5, 3) => 4,
            (5, _) => 2,
            _ => row,
        };
        if next == current {
            return Ok(Step::Close);
        }
        match next {
            1 if world.apply(Action::ToggleRun) != Outcome::Running => {
                let legs = world.injuries().is_some_and(|body| !body.can_run());
                let (ko, en) = if legs {
                    (
                        "멀쩡한 다리가 둘 있어야 달릴 수 있습니다.",
                        "You need two functional legs to run.",
                    )
                } else {
                    ("너무 지쳐서 달릴 수 없습니다.", "You're too tired to run.")
                };
                game.observe_message(Message::new(Tone::Danger, ko, en));
                return Ok(Step::Close);
            }
            1 => {}
            2 => world.set_posture(Posture::Standing)?,
            3 => world.set_posture(Posture::Crouching)?,
            4 => world.set_posture(Posture::Prone)?,
            _ => bail!("invalid movement mode"),
        }
        // Somebody knocked down can still lie there after the attempt.
        if movement_row(world) == next {
            let (ko, en) = movement_words(world.is_riding(), current, next);
            game.tell(Message::new(Tone::Plain, ko, en));
        }
        Ok(Step::Then(After::Map))
    },
};

pub(super) const MORALE: PanelDef = PanelDef {
    id: "morale",
    key: None,
    label: ("의욕", "Morale"),
    available: |game| game.mission.scenario_world() && game.mission.training().is_some(),
    open: |_| Step::Free,
    content: |game, _, language| crate::view::morale::list(game, language, MORALE.id),
    choose: |_, _, _| bail!("morale is read-only"),
};
