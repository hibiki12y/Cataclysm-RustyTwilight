//! The mission journal has no conversation partner and no world actions.
use anyhow::{bail, ensure, Result};
use crt_core::{
    community::{Npc, Quest, QuestStatus, Refuge, ScenarioMission},
    World,
};
use serde::{Deserialize, Serialize};

use super::{Mode, Session};

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum MissionTab {
    Active,
    Completed,
    Failed,
}

pub(crate) enum MissionEntry<'a> {
    Opening(&'a ScenarioMission),
    Refuge(&'a Refuge),
    Assignment(&'a Npc, usize, &'a Quest),
}

impl MissionTab {
    fn adjacent(self, forward: bool) -> Self {
        use MissionTab::*;
        match (self, forward) {
            (Active, true) | (Failed, false) => Completed,
            (Completed, true) | (Active, false) => Failed,
            (Failed, true) | (Completed, false) => Active,
        }
    }

    /// Use the actual quest index even when a previous offer is still unaccepted.
    pub(crate) fn entries<'a>(
        self,
        world: &'a World<'_>,
    ) -> impl Iterator<Item = MissionEntry<'a>> + 'a {
        world
            .opening_missions()
            .map(MissionEntry::Opening)
            .chain(world.refuge_mission().map(MissionEntry::Refuge))
            .chain(world.npcs().flat_map(|npc| {
                npc.quests()
                    .enumerate()
                    .map(move |(index, quest)| MissionEntry::Assignment(npc, index, quest))
            }))
            .filter(move |entry| {
                let completed = match entry {
                    MissionEntry::Opening(q) => q.completed_at.is_some(),
                    MissionEntry::Refuge(q) => q.completed_at.is_some(),
                    MissionEntry::Assignment(_, _, q) => {
                        return matches!(
                            (self, q.status),
                            (Self::Active, QuestStatus::Active)
                                | (Self::Completed, QuestStatus::Completed)
                                | (Self::Failed, QuestStatus::Failed)
                        )
                    }
                };
                matches!(
                    (self, completed),
                    (Self::Active, false) | (Self::Completed, true)
                )
            })
    }
}

impl Session<'_> {
    pub(in crate::controls) fn begin_journal(&mut self) -> Result<()> {
        ensure!(
            self.mission.scenario_world()
                && self.mission.world.community_enabled()
                && !self.mission.phase.finished(),
            "no mission journal"
        );
        self.cancel();
        self.mode = Mode::Community;
        self.community.journal = Some(MissionTab::Active);
        Ok(())
    }

    pub(super) fn journal_key(&mut self, tab: MissionTab, key: char) -> Result<()> {
        match key {
            '[' | ']' => {
                self.community.journal = Some(tab.adjacent(key == ']'));
                self.community.index = 0;
            }
            'j' | 'k' => {
                let n = tab.entries(&self.mission.world).count().max(1);
                let step = if key == 'j' { 1 } else { n - 1 };
                self.community.index = (self.community.index + step) % n;
            }
            '.' | '"' | 'm' => self.cancel(),
            _ => bail!("choose a mission or a journal tab"),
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
            tests::{assert_same, checkout, encode, Table},
            Command, Input,
        },
        controls::{CommunityInput, CommunityMenu},
        mission::Start,
        view::Language,
    };
    use crt_core::{character::CharacterOptions, Survivor};

    /// M stays independent of nearby offers. Save on the completed tab and
    /// resume before opening C, then verify that no time or action was spent.
    #[test]
    fn scenario_mission_journal_is_separate_from_talk() {
        let (data, maps) = checkout();
        let options = CharacterOptions {
            name: Some("Lee".into()),
            map_start: true,
            location: Some("sloc_shelter".into()),
            ..Default::default()
        };
        let mut game = Session::new(
            Start {
                campaign: true,
                scenario_world: true,
                frontier_spawns: Some(false),
                seed: Some(42),
                character: Some(&options),
                survivor: Some(Survivor::new(data)),
                ..Default::default()
            }
            .build(data, Some(maps))
            .unwrap(),
        );
        let mut table = Table::new(&game);
        table.press(Input::Char('M'), &mut game);
        assert_eq!(game.community.journal, Some(MissionTab::Active));
        assert_eq!(MissionTab::Active.entries(&game.mission.world).count(), 0);
        assert!(game.community_info().get("nearby").is_none());
        assert!(Language::En.choices(&game).is_empty());
        for direction in [
            Input::Up,
            Input::Down,
            Input::Left,
            Input::Right,
            Input::Right,
        ] {
            table.press(direction, &mut game);
            assert_eq!(game.community.index, 0);
        }
        assert_eq!(game.community.journal, Some(MissionTab::Completed));
        let saved = encode(&game);
        let mut restored = checkpoint::decode_with_maps(&saved, data, maps).unwrap();
        assert_same(&game, &restored, "open journal");
        for invalid in [
            CommunityMenu {
                index: 1,
                ..game.community.clone()
            },
            CommunityMenu {
                input: CommunityInput::Accept,
                ..game.community.clone()
            },
        ] {
            assert!(!invalid.valid(&game.mission, game.mode));
        }
        assert!(restored.key('a').is_err());
        table.done(Command::Back {}, &mut restored);
        table.done(Command::Key { key: '"' }, &mut restored);
        assert_eq!(restored.mode, Mode::Community);
        assert!(restored.community.journal.is_none());
        assert!(restored.community_info().get("nearby").is_some());
        assert_eq!(restored.mission.world.elapsed_moves(), 0);
        assert!(restored.commands().is_empty());
    }
}
