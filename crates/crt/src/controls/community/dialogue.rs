//! Dialogue browsing is free. Keep a cursor and the chosen response in the
//! menu, and reconstruct all text from the live quest and last mission report.
//! The list `talk` holds a whole conversation by the topics of BN.

use super::{CommunityInput, CommunityMenu, Mission, Mode, Npc};
use crate::controls::{
    panels::{After, Deed, PanelDef, Step},
    Session,
};
use crate::mission::CampaignRules;
use crate::view::community::topics::{self, Outcome};
use anyhow::{bail, ensure, Context, Result};
use crt_core::community::{
    MissionDefinition, MissionTopic, NpcAction, NpcReport, QuestStatus, Speech, TalkMenu,
};
use crt_core::{gates, Action};
use serde::{Deserialize, Serialize};

pub(crate) const TALK: PanelDef = PanelDef {
    id: "talk",
    key: None,
    label: ("대화하기", "Talk"),
    available,
    open: |_| Step::Free,
    content: topics::content,
    choose,
};

/// A line and the accepted answer in this open window. Keep the source
/// text so changing the language also translates earlier exchanges.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Exchange {
    pub line: Speech,
    pub reply: crt_core::community::TalkReply,
}

/// BN groups these four topics together. Switching from one to another
/// always returns to the original conversation on the first Okay.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Aside {
    Look,
    Size,
    Yell,
    Opinion,
}

impl Aside {
    pub(crate) fn key(key: char) -> Option<Self> {
        Some(match key {
            'L' => Self::Look,
            'S' => Self::Size,
            'Y' => Self::Yell,
            'O' => Self::Opinion,
            _ => return None,
        })
    }
}

/// Preserve the reply selection, reading position and filter behind the aside.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct DialogueAside {
    pub topic: Aside,
    pub row: Option<u64>,
    pub read: u16,
    pub filter: String,
}

/// Between the highest resident id and the lowest hashed reply id (1 << 52).
pub(crate) const OKAY: u64 = 1 << 32;

/// The rules and the situation that allow a talk of the topics of BN.
fn may_talk(game: &Mission) -> bool {
    let world = &game.world;
    #[cfg(feature = "lua")]
    if world.has_lua_dialogue() {
        return false;
    }
    world.in_wave(gates::NPC_DIALOGUE_UI)
        && world.community_enabled()
        && !game.phase.finished()
        // Opening a talk takes a turn, and a vehicle in motion moves on.
        && !world.boarded_vehicle().is_some_and(|v| v.speed != 0)
}

/// Asked for every frame, so it must not read the conversation.
fn available(game: &Session) -> bool {
    let world = &game.mission.world;
    may_talk(&game.mission)
        && (world.talking_to().is_some() || topics::partners(world).next().is_some())
}

/// Respond using the reach checks of the current conversation. Starting a
/// distant conversation is a chat action and never uses the adjacent opener.
fn respond(world: &mut crt_core::World, id: u32, action: NpcAction) -> Result<NpcReport> {
    if world.can_chat_at_distance(id) {
        world.chat_at_distance(id, action)
    } else {
        world.interact_npc(id, action)
    }
}

fn choose(game: &mut Session, row: u64, deed: &Deed) -> Result<Step> {
    let &Deed::Act(key) = deed else {
        bail!("no such action");
    };
    if row == 0 {
        ensure!(key == 'x', "no such action");
        let world = &mut game.mission.world;
        let id = world.talking_to().context("nobody is talking")?;
        respond(world, id, NpcAction::Leave)?;
        return Ok(Step::Then(After::Map));
    }
    if let Ok(id) = u32::try_from(row) {
        ensure!(key == '.', "no such action");
        let world = &mut game.mission.world;
        ensure!(
            world.talking_to() != Some(id),
            "this resident already talks with you"
        );
        world.interact_npc(id, NpcAction::Open)?;
        return Ok(after(game, id, false));
    }
    ensure!(matches!(key, '.' | 'y'), "no such action");
    let world = &game.mission.world;
    let id = world.talking_to().context("nobody is talking")?;
    let view = world.conversation(id).context("nobody is talking")?;
    let ids = topics::reply_ids(id, &view);
    let index = ids.iter().position(|&r| r == row);
    let index = index.context("this reply is gone")?;
    let reply = &view.replies[index];
    ensure!(reply.locked.is_none(), "this reply is locked");
    let trial = reply.trial;
    let name = world.npc(id).map_or(String::new(), |npc| npc.name.clone());
    let topic = view.topic.clone();

    let report = respond(&mut game.mission.world, id, NpcAction::Reply(index))?;
    let step = report.talk.clone().unwrap_or_default();
    let world = &game.mission.world;
    let hostile = world.npc(id).is_some_and(|npc| npc.hostile);
    let open = world.talking_to() == Some(id);
    // BN gives a lesson as the payment of the mission that the talk is about.
    let quest = (topic == "TALK_MISSION_SUCCESS")
        .then(|| world.talk_mission(id))
        .flatten();
    let train = step.menu == Some(TalkMenu::Train);
    // Every way to a lesson screen needs a teacher whose skills can be seen.
    let teaches = |npc: &Npc| CommunityMenu::default().can_browse_skills(world, npc);
    let nothing = train && !world.npc(id).is_some_and(teaches);
    let message = topics::result(
        &game.mission.world,
        &Outcome {
            name: &name,
            trial,
            hostile,
            interrupted: !step.ended && !open && !hostile,
            nothing_to_learn: nothing,
        },
        &report,
    );
    if let Some(message) = message {
        game.tell(message);
    }
    Ok(match step.menu {
        Some(TalkMenu::Trade) => Step::Then(After::Trade(id)),
        Some(TalkMenu::Train) => Step::Then(After::Lessons { id, quest }),
        None => after(game, id, open),
    })
}

/// The list stays while the talk goes on.
fn after(game: &Session, id: u32, open: bool) -> Step {
    if open || game.mission.world.talking_to() == Some(id) {
        Step::Changed
    } else {
        Step::Then(After::Map)
    }
}

impl Session<'_> {
    pub(in crate::controls) fn dialogue_aside(&mut self, row: u64, action: char) -> Result<()> {
        let Some(topic) = Aside::key(action) else {
            ensure!(
                matches!((row, action), (OKAY, '.') | (0, 'x')),
                "no such reply"
            );
            let previous = self.panel.aside.take().context("no quick topic")?;
            self.panel.row = previous.row;
            self.panel.read = previous.read;
            self.panel.filter = previous.filter;
            return Ok(());
        };
        if topic == Aside::Yell {
            let id = self
                .mission
                .world
                .talking_to()
                .context("nobody is talking")?;
            // Use the ordinary shout, including its clock, noise, interruptions
            // and replay key. Never reopen a talk interrupted by that turn.
            let panel = std::mem::take(&mut self.panel);
            self.act('&', Action::Shout);
            if self.settle()?
                || self.mode != Mode::Move
                || !may_talk(&self.mission)
                || self.mission.world.talking_to() != Some(id)
            {
                return Ok(());
            }
            self.mode = Mode::Panel;
            self.panel = panel;
            if !matches!(self.mission.last, Some((crt_core::Outcome::Shouted, _))) {
                return Ok(());
            }
        }
        let previous = DialogueAside {
            topic,
            row: self.panel.row.take(),
            read: std::mem::take(&mut self.panel.read),
            filter: std::mem::take(&mut self.panel.filter),
        };
        self.panel.aside.get_or_insert(previous).topic = topic;
        Ok(())
    }

    pub(in crate::controls) fn pending_exchange(&self, row: u64) -> Option<Exchange> {
        if row == 0 || !self.mission.scenario_world() {
            return None;
        }
        let world = &self.mission.world;
        let id = world.talking_to()?;
        let view = world.conversation(id)?;
        let index = topics::reply_ids(id, &view)
            .into_iter()
            .position(|r| r == row)?;
        Some(Exchange {
            line: view.speech,
            reply: view.replies.into_iter().nth(index)?,
        })
    }

    /// Whether the open list has pages and a text to read on. It is asked for
    /// every key, so it does not build the list.
    pub(crate) fn paged_list(&self) -> bool {
        self.panel().is_some_and(|menu| self.paged(&menu.id))
    }

    /// Whether the list of this id has a text now.
    pub(in crate::controls) fn paged(&self, id: &str) -> bool {
        (id == TALK.id && self.mission.world.talking_to().is_some())
            || (id == crate::view::diary::ID && !self.mission.diary.is_empty())
    }

    /// The screen that follows the talk. Without it the map stays.
    pub(crate) fn show_after(&mut self, after: After) {
        let (id, quest) = match after {
            After::Map => return,
            // Without a gun the map stays.
            After::Aim => return drop(self.begin_aim(None)),
            After::Distractions => return drop(self.open_panel("distractions")),
            After::Debug => return drop(self.open_panel(crate::controls::debug_menu::PANEL.id)),
            After::Trade(id) => (id, None),
            After::Lessons { id, quest } => (id, quest),
        };
        let world = &self.mission.world;
        let found = CommunityMenu::neighbors(world).enumerate();
        let Some((index, npc)) = found.into_iter().find(|(_, npc)| npc.id == id) else {
            return;
        };
        let mut menu = CommunityMenu {
            npc: index,
            ..Default::default()
        };
        if matches!(after, After::Trade(_)) {
            menu.input = CommunityInput::Buy;
            if world.talking_to() == Some(id) && super::deals(world) {
                menu.deal = Some(super::Draft {
                    return_talk: true,
                    ..super::Draft::default()
                });
            }
        } else {
            // An unfinished lesson is resumed from the first mission, and a
            // save refuses any other one.
            let paid = quest.filter(|_| world.pending_lesson(id).is_none());
            menu.quest_index = paid.unwrap_or(0);
            if quest.is_some() && menu.can_train(world, npc) {
                menu.input = CommunityInput::Train;
            } else {
                menu.quest_index = 0;
                if let Some(offer) = menu.private_offer(world, npc) {
                    menu.input = CommunityInput::training_menu(offer);
                } else if menu.can_browse_skills(world, npc) {
                    menu.input = CommunityInput::Teach;
                } else {
                    return;
                }
            }
        }
        self.mode = Mode::Community;
        self.community = menu;
    }
}

impl CommunityMenu {
    /// Whether `.` on the talk page starts a talk of the topics of BN. Quest
    /// contacts and Dave keep their own page there.
    pub(crate) fn can_converse(&self, game: &Mission, npc: &Npc) -> bool {
        let world = &game.world;
        #[cfg(feature = "lua")]
        if self.lua.is_some() {
            return false;
        }
        may_talk(game)
            && !self.field
            && self.input == CommunityInput::Talk
            && world.npc_in_reach(npc)
            && !world.quest_contact(npc.id)
            && world.dave_dialogue(npc.id).is_none()
    }
}

impl Session<'_> {
    /// Open the talk with a resident from their page.
    pub(in crate::controls) fn start_talk(&mut self, id: u32) -> Result<()> {
        if self.mission.world.talking_to() == Some(id) {
            return self.open_panel(TALK.id);
        }
        self.begin(TALK.id, id.into(), Deed::Act('.'))
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum Reading {
    Declined,
    Reply,
}

#[derive(Serialize)]
pub(crate) struct MissionSpeech<'a> {
    pub mission: &'a str,
    pub name: &'a str,
    pub topic: MissionTopic,
    pub text: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub offer: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub advice: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub next: Option<&'a str>,
}

impl CommunityMenu {
    fn supports_dialogue(&self, game: &Mission, npc: &Npc) -> bool {
        #[cfg(feature = "lua")]
        if self.lua.is_some() {
            return false;
        }
        !self.field
            && game
                .campaign
                .as_ref()
                .is_some_and(|c| c.rules >= CampaignRules::MissionDialogue)
            && game.world.mission_variables().is_some()
            && game.world.npc_in_reach(npc)
    }

    /// The preview, F1 menu, replay and restore must all agree on this
    /// specific assignment, even when a giver has several imported jobs.
    pub(crate) fn claim_chance(&self, game: &Mission, npc: &Npc) -> Option<u8> {
        use CommunityInput::*;
        if self.reading()
            || !matches!(self.input, Talk | Mission | Complete | ClaimVictory)
            || !self.supports_dialogue(game, npc)
            || game.campaign.as_ref()?.rules < CampaignRules::MissionClaims
        {
            return None;
        }
        game.world.mission_claim_chance(npc.id, self.quest_index)
    }

    pub(crate) fn can_decline(&self, game: &Mission, npc: &Npc) -> bool {
        self.supports_dialogue(game, npc)
            && npc
                .quests()
                .nth(self.quest_index)
                .is_some_and(|q| q.status == QuestStatus::Offered)
            && game.world.expedition_offer(npc.id)
    }

    fn recent<'a>(
        &self,
        game: &'a Mission,
        npc: &Npc,
    ) -> Option<(&'a MissionDefinition, MissionTopic)> {
        let report = game.community_report().filter(|r| r.id == npc.id)?;
        if let Some(claim) = &report.claim {
            let topic = if claim.success {
                MissionTopic::Success
            } else {
                MissionTopic::SuccessLie
            };
            return Some((game.world.mission_definition(&claim.mission)?, topic));
        }
        // A successful hand-in can replace the selected job immediately.
        // Resolve the completed ID, never the successor's unused success line.
        if let Some(id) = &report.completed {
            return Some((game.world.mission_definition(id)?, MissionTopic::Success));
        }
        if report.input == CommunityInput::Train {
            // Resuming a lesson does not report a second job. The reply
            // still belongs to the assignment that paid for this lesson.
            let lesson = game.world.mission_lessons()?.get(&npc.id)?;
            return Some((
                game.world.mission_definition(lesson.mission.as_deref()?)?,
                MissionTopic::Success,
            ));
        }
        let quest = npc.quests().nth(self.quest_index)?;
        let def = game.world.mission_definition(&quest.id)?;
        match report.input {
            CommunityInput::Accept
            | CommunityInput::Dave(crt_core::community::DaveReply::Promise)
                if quest.accepted_at
                    == Some(game.world.elapsed_moves().checked_sub(report.moves)?)
                    && report.message == def.events.accepted =>
            {
                Some((def, MissionTopic::Accepted))
            }
            CommunityInput::Abandon
                if quest.status == QuestStatus::Failed && report.message == def.events.failure =>
            {
                Some((def, MissionTopic::Failure))
            }
            _ => None,
        }
    }

    pub(crate) fn can_read_reply(&self, game: &Mission, npc: &Npc) -> bool {
        self.supports_dialogue(game, npc) && self.recent(game, npc).is_some()
    }

    /// Imported follow-ups keep the old journal entry. M opens that
    /// entry, while N is the way to reach the next assignment.
    pub(crate) fn can_cycle_claim_reply(&self, game: &Mission, npc: &Npc) -> bool {
        self.reading == Some(Reading::Reply)
            && game
                .community_report()
                .is_some_and(|r| r.id == npc.id && r.claim.is_some())
            && npc.quests().count() > 1
    }

    pub(crate) fn reading(&self) -> bool {
        self.reading.is_some()
    }

    pub(crate) fn speech<'a>(&self, game: &'a Mission, npc: &Npc) -> Option<MissionSpeech<'a>> {
        use MissionTopic::*;
        if !self.supports_dialogue(game, npc)
            || !matches!(
                self.input,
                CommunityInput::Mission
                    | CommunityInput::Accept
                    | CommunityInput::Complete
                    | CommunityInput::ClaimVictory
                    | CommunityInput::Volunteer
                    | CommunityInput::Abandon
            )
        {
            return None;
        }
        let quest = npc.quests().nth(self.quest_index)?;
        let def = game.world.mission_definition(&quest.id)?;
        let (def, topic) = match self.reading {
            Some(Reading::Reply) => self.recent(game, npc)?,
            Some(Reading::Declined) if self.can_decline(game, npc) => (def, Rejected),
            Some(Reading::Declined) => return None,
            None if game.world.mission_claim_exposed(npc.id, self.quest_index) => (def, SuccessLie),
            None => (
                def,
                match quest.status {
                    QuestStatus::Offered
                        if self.input == CommunityInput::Accept
                            && def.mission_line(Offer).is_some() =>
                    {
                        Offer
                    }
                    QuestStatus::Offered
                        if def.mission_line(Describe).is_some()
                            || def.mission_line(Offer).is_none() =>
                    {
                        Describe
                    }
                    QuestStatus::Offered => Offer,
                    QuestStatus::Active => Inquire,
                    QuestStatus::Completed => Success,
                    QuestStatus::Failed => Failure,
                },
            ),
        };
        let mut text = def.mission_line(topic);
        if topic == Describe && text.is_none() && !def.description.trim().is_empty() {
            text = Some(&def.description);
        }
        let next = if matches!(topic, Success | SuccessLie) {
            // M opens this slot. Other imported jobs use N, and must not
            // be advertised as the active selection after a hand-in.
            def.followup
                .as_deref()
                .filter(|id| quest.status == QuestStatus::Offered && quest.id == *id)
        } else {
            None
        };
        Some(MissionSpeech {
            mission: &def.id,
            name: if def.name.trim().is_empty() {
                &def.id
            } else {
                &def.name
            },
            topic,
            text,
            offer: (topic == Describe)
                .then(|| def.mission_line(Offer))
                .flatten()
                .filter(|s| Some(*s) != text),
            advice: matches!(topic, Describe | Offer | Inquire)
                .then(|| def.mission_line(Advice))
                .flatten(),
            next,
        })
    }
}
