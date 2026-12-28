//! Named actions that need more context than one existing session key.
//! The client chooses an action, the session validates its context and the
//! existing controls still record each actual change in the replay history.
mod ammo;
mod attack;
mod chat;
mod doors;
mod preferences;
mod social;
#[cfg(test)]
mod tests;

pub(super) use ammo::{AMMO, RELOAD, UNLOAD};
pub(super) use attack::ATTACK;
pub(super) use chat::{CHAT, SPEECH_LENGTH};
pub(crate) use preferences::ScenarioControls;
pub(super) use social::{FACTIONS, PERKS};

use anyhow::{bail, ensure, Context, Result};
use crt_core::{Action, Direction, EdgeSubject, MonsterAttitude, Outcome, Posture};

use super::{
    panels::{After, Deed, Step},
    step_key, transfer, Mode, PanelDef, PowersPage, Session, TacticsPage,
};
use crate::{
    messages::Message,
    safe_mode,
    view::{
        marks::Tone,
        panels::{ListPanel, PanelRow},
        View,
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

    pub(crate) fn scenario_action(&mut self, id: &str) -> Result<()> {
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
            self.mission.scenario_world()
                && self.mode == Mode::Move
                && !self.mission.phase.finished()
                && !self.start_menu_visible()
                && self.theft.is_none()
                && self.stair_push.is_none()
                && self.autodriving().is_none()
                && world.arrest_question().is_none()
                && world.animal_work().is_none()
                && world.pet_stash_activity().is_none(),
            "finish the current action first"
        );
        ensure!(
            !world.boarded_vehicle().is_some_and(|v| v.speed != 0)
                || matches!(id, "morale" | "safemode")
                || matches!(id, "examine" | "examine_manual") && !world.passenger_only(),
            "brake first"
        );
        match id {
            "inventory" | "wear" | "take_off" | "eat" | "read" | "wield" | "drop" | "drop_adj"
            | "throw" | "disassemble" | "organize" => self.begin_item_action(id),
            "pickup_all" => self.begin_pickup_list(None),
            "open" | "open_manual" => self.scenario_door(true, id == "open"),
            "close" | "close_manual" => self.scenario_door(false, id == "close"),
            "examine" | "examine_manual" | "peek" | "pickup" | "pickup_manual" | "listitems"
            | "compare" | "jump" | "jump_manual" => self.begin_interaction(id),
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
                self.begin_rest();
                self.rest_key('z')
            }
            "apply_wielded" => {
                let weapon = world.weapon_instance().context("empty hands")?;
                self.activate_item(weapon)
            }
            "safemode" => {
                self.perform(&safe_mode::PANEL, 0, Deed::Act(safe_mode::TOGGLE))?;
                let (ko, en) = if self.safe_mode.enabled {
                    ("안전 모드를 켰습니다.", "Safe mode ON!")
                } else {
                    ("안전 모드를 껐습니다.", "Safe mode OFF!")
                };
                self.tell(Message::new(Tone::Plain, ko, en));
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
            for range in 1..=world.reach().max(1) {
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
                            && m.attitude(world.player()) == MonsterAttitude::Attack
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
        if let Some(message) = self.safe_mode.check_step(&self.mission) {
            self.tell(message);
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
            lang.text("이동 방식 선택", "Change to which movement mode?"),
        );
        for (i, (key, ko, en)) in [
            ("r", "달리기", "Run"),
            ("w", "걷기", "Walk"),
            ("c", "웅크리기", "Crouch"),
            ("p", "엎드리기", "Prone"),
            ("\"", "이동 방식 전환", "Cycle move mode"),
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
            1 => ensure!(
                world.apply(Action::ToggleRun) == Outcome::Running,
                "cannot run"
            ),
            2 => world.set_posture(Posture::Standing)?,
            3 => world.set_posture(Posture::Crouching)?,
            4 => world.set_posture(Posture::Prone)?,
            _ => bail!("invalid movement mode"),
        }
        Ok(Step::Then(After::Map))
    },
};

pub(super) const MORALE: PanelDef = PanelDef {
    id: "morale",
    key: None,
    label: ("사기", "Morale"),
    available: |game| game.mission.scenario_world() && game.mission.training().is_some(),
    open: |_| Step::Free,
    content: |game, _, language| {
        let points = game.mission.training().map_or(0, |t| t.effective_morale());
        let mut list = ListPanel::new(
            MORALE.id,
            format!("{}  {points:+}", language.text("사기", "Morale")),
        );
        let view = View {
            language,
            color: false,
        };
        for (i, source) in game.mood_causes().iter().enumerate() {
            let name = view.morale_name(&game.mission, source, 72);
            list.rows.push(PanelRow::new(
                i as u64 + 1,
                [name, format!("{:+}", source.points)],
            ));
        }
        list.empty = Some(
            language
                .text(
                    "사기에 영향을 주는 요인이 없습니다.",
                    "Nothing affects your morale.",
                )
                .into(),
        );
        list
    },
    choose: |_, _, _| bail!("morale is read-only"),
};
