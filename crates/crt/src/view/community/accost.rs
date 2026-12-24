//! The attack and disarm entries of a resident: the hint on the first page
//! and the question that BN asks before either.
use crt_core::{community::Npc, World};

use super::super::{fit_name, View};
use crate::controls::{Accost, CommunityInput, CommunityMenu, ATTACK, DISARM};

impl View {
    /// The keys that this resident is open to, if they stand in reach.
    pub(super) fn accost_hint(
        &self,
        menu: &CommunityMenu,
        world: &World,
        npc: &Npc,
        width: usize,
    ) -> Option<String> {
        if menu.input != CommunityInput::Talk || !world.can_accost(npc.id) {
            return None;
        }
        let tr = |ko, en| self.language.text(ko, en);
        let mut text = format!("{ATTACK} {}", tr("공격", "Attack"));
        if world.can_disarm(npc.id) {
            text.push_str(&format!("   {DISARM} {}", tr("무장 해제", "Disarm")));
        }
        Some(format!("  {}", fit_name(&text, width)))
    }

    /// The lines of the question, without the title and the key line.
    pub(super) fn accost_question(&self, menu: &CommunityMenu, name: &str) -> Option<[String; 3]> {
        let tr = |ko, en| self.language.text(ko, en);
        let act = match menu.accost? {
            Accost::Attack => tr("공격", "Attack"),
            Accost::Disarm => tr("무장 해제", "Disarm"),
        };
        Some([
            format!("{act}: {name}"),
            tr(
                "공격받을 수 있습니다!  계속할까요?",
                "You may be attacked!  Proceed?",
            )
            .to_owned(),
            tr("Y 계속   N 취소", "Y proceed   N cancel").to_owned(),
        ])
    }
}
