//! Attack or disarm the chosen resident, the entries of BN's NPC menu. Both
//! ask first, because the resident turns against the survivor.
use anyhow::{ensure, Context, Result};
use crt_core::{Disarm, Steal, World};
use serde::{Deserialize, Serialize};

use super::Session;
use crate::{messages::Message, mission::Phase, view::marks::Tone, view::names::resident_names};

pub(crate) const ATTACK: char = '*';
pub(crate) const DISARM: char = '/';
pub(crate) const STEAL: char = '-';

/// What waits for Y or N.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Accost {
    Attack,
    Disarm,
    /// The chosen thing of `World::steal_choices`.
    Steal(u16),
}

impl Accost {
    fn key(self) -> char {
        match self {
            Self::Attack => ATTACK,
            Self::Disarm => DISARM,
            Self::Steal(_) => STEAL,
        }
    }

    pub(super) fn possible(self, world: &World, id: u32) -> bool {
        match self {
            Self::Attack => world.can_accost(id),
            Self::Disarm => world.can_disarm(id),
            Self::Steal(choice) => usize::from(choice) < world.steal_choices(id).len(),
        }
    }
}

impl Session<'_> {
    /// A key of the attack and disarm entries. None for any other key, and
    /// for every key under rules that do not have them.
    pub(super) fn accost_key(&mut self, key: char) -> Option<Result<()>> {
        if let Some(accost) = self.community.accost {
            return match key {
                'y' => Some(self.accost(accost)),
                'n' => {
                    self.community.accost = None;
                    Some(Ok(()))
                }
                '"' => None,
                'j' | 'k' if matches!(accost, Accost::Steal(_)) => {
                    Some(self.next_loot(accost, key == 'j'))
                }
                _ => Some(Err(anyhow::anyhow!("answer Y or N first"))),
            };
        }
        let accost = match key {
            ATTACK => Accost::Attack,
            DISARM => Accost::Disarm,
            STEAL if self.mission.world.ownership_enabled() => Accost::Steal(0),
            _ => return None,
        };
        let world = &self.mission.world;
        if self.community.field || !world.in_wave(crt_core::gates::NPC_AGGRESSION) {
            return None;
        }
        Some(self.ask_accost(accost))
    }

    fn ask_accost(&mut self, accost: Accost) -> Result<()> {
        let world = &self.mission.world;
        let npc = self
            .community
            .selected(world)
            .context("no adjacent survivor")?;
        ensure!(
            world.left_body() != Some(npc.id),
            "cannot do that to your old body"
        );
        ensure!(world.can_accost(npc.id), "move closer to interact");
        ensure!(
            accost.possible(world, npc.id),
            "there is nothing that you can take from them"
        );
        self.community.accost = Some(accost);
        Ok(())
    }

    fn next_loot(&mut self, accost: Accost, forward: bool) -> Result<()> {
        let world = &self.mission.world;
        let npc = self
            .community
            .selected(world)
            .context("no adjacent survivor")?;
        let count = world.steal_choices(npc.id).len();
        let Accost::Steal(choice) = accost else {
            return Ok(());
        };
        ensure!(count > 0, "there is nothing that you can take from them");
        let step = if forward { 1 } else { count - 1 };
        let next = (usize::from(choice) + step) % count;
        self.community.accost = Some(Accost::Steal(u16::try_from(next)?));
        Ok(())
    }

    fn accost(&mut self, accost: Accost) -> Result<()> {
        ensure!(!self.mission.phase.finished(), "campaign has ended");
        let world = &mut self.mission.world;
        let npc = self
            .community
            .selected(world)
            .context("no adjacent survivor")?;
        let (id, name) = (npc.id, resident_names(world, &npc.name));
        // The item is chosen with J after the key.
        let chosen = match accost {
            Accost::Steal(choice) => usize::from(choice),
            _ => 0,
        };
        let command = format!(
            "\"{}{}{}y",
            "]".repeat(self.community.npc),
            accost.key(),
            "j".repeat(chosen)
        );
        let before = world.elapsed_moves();
        let (outcome, message) = match accost {
            Accost::Steal(_) => (
                None,
                Some(steal_message(world.steal_from_resident(id, chosen)?, &name)),
            ),
            Accost::Attack => (Some(world.attack_resident(id)?), None),
            Accost::Disarm => (
                None,
                Some(disarm_message(world.disarm_resident(id)?, &name)),
            ),
        };
        let spent = self.mission.world.elapsed_moves() - before;
        self.mission.clear_work_reports();
        self.mission.last = outcome.map(|outcome| (outcome, spent));
        if self.mission.world.hp() == 0 {
            self.mission.phase = Phase::Dead;
        }
        self.cancel();
        self.legacy_pickup = None;
        self.commands.truncate(self.committed);
        self.commands.push_str(&command);
        self.commit_commands();
        if let Some(message) = message {
            self.announce(crate::controls::Notice::Kept(message));
        }
        Ok(())
    }
}

pub(super) fn disarm_message(result: Disarm, [name_ko, name]: &[String; 2]) -> Message {
    let (tone, ko, en) = match result {
        Disarm::Missed => (
            Tone::Warn,
            format!("{name_ko}의 무기를 노렸지만 빗나갔다!"),
            format!("You lunge for {name}'s weapon, but miss!"),
        ),
        Disarm::Taken => (
            Tone::Good,
            format!("{name_ko}에게서 무기를 빼앗았다!"),
            format!("You take the weapon from {name}!"),
        ),
        Disarm::Dropped => (
            Tone::Good,
            format!("{name_ko}의 무기가 근처에 떨어졌다!"),
            format!("{name}'s weapon drops nearby!"),
        ),
        Disarm::Held => (
            Tone::Warn,
            format!("{name_ko}은(는) 무기를 놓지 않았다."),
            format!("{name} keeps hold of the weapon."),
        ),
    };
    Message::new(tone, &ko, &en)
}

pub(super) fn steal_message(result: Steal, [name_ko, name]: &[String; 2]) -> Message {
    let (tone, ko, en) = match result {
        Steal::Taken => (
            Tone::Good,
            format!("{name_ko}에게서 몰래 훔쳤다!"),
            format!("You sneakily steal from {name}!"),
        ),
        Steal::Missed => (
            Tone::Warn,
            format!("{name_ko}에게서 못 훔쳤지만 들키지 않았다."),
            format!("You failed to steal from {name}, unnoticed."),
        ),
        Steal::Caught => (
            Tone::Warn,
            format!("{name_ko}에게서 훔치다 들켰다!"),
            format!("You failed to steal from {name}!"),
        ),
    };
    Message::new(tone, &ko, &en)
}
