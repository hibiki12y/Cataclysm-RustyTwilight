//! The attack and disarm entries of a resident: the hint on the first page
//! and the question that BN asks before either.
use crt_core::{community::Npc, World};

use super::super::{fit_name, View};
use crate::controls::{Accost, CommunityInput, CommunityMenu, ATTACK, DISARM, STEAL};

impl View {
    /// The keys that this resident is open to, if they stand in reach.
    pub(super) fn accost_hint(
        &self,
        menu: &CommunityMenu,
        world: &World,
        npc: &Npc,
        width: usize,
    ) -> Option<String> {
        if menu.input != CommunityInput::Talk
            || !world.can_accost(npc.id)
            || world.left_body() == Some(npc.id)
        {
            return None;
        }
        let tr = |ko, en| self.language.text(ko, en);
        let mut text = format!("{ATTACK} {}", tr("공격", "Attack"));
        if world.can_disarm(npc.id) {
            text.push_str(&format!("   {DISARM} {}", tr("무장 해제", "Disarm")));
        }
        if !world.steal_choices(npc.id).is_empty() {
            text.push_str(&format!("   {STEAL} {}", tr("훔치기", "Steal")));
        }
        Some(format!("  {}", fit_name(&text, width)))
    }

    /// The lines of the question, without the title and the key line.
    pub(super) fn accost_question(
        &self,
        menu: &CommunityMenu,
        world: &World,
        npc: &Npc,
    ) -> Option<[String; 3]> {
        let tr = |ko, en| self.language.text(ko, en);
        let name = self.language.resident_name(world, &npc.name);
        let mut keys = tr("Y 계속   N 취소", "Y proceed   N cancel");
        let what = match menu.accost? {
            Accost::Attack => format!("{}: {name}", tr("공격", "Attack")),
            Accost::Disarm => format!("{}: {name}", tr("무장 해제", "Disarm")),
            Accost::Steal(choice) => {
                keys = tr(
                    "Y 계속   N 취소   J/K 다른 물품",
                    "Y proceed   N cancel   J/K other item",
                );
                let choices = world.steal_choices(npc.id);
                let loot = choices.get(usize::from(choice))?;
                let id = world.item_id(loot.kind);
                let item = world.map().catalog().item_definition(id);
                let item = item.map_or(id, |def| self.language.item_name(def));
                format!(
                    "{} {}/{}: {item}",
                    tr("훔치기", "Steal"),
                    choice + 1,
                    choices.len()
                )
            }
        };
        Some([
            what,
            tr(
                "공격받을 수 있습니다! 계속 진행합니까?",
                "You may be attacked!  Proceed?",
            )
            .to_owned(),
            keys.to_owned(),
        ])
    }
}
