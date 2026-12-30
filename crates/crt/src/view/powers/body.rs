//! The rows of the body powers on the Abilities page.

use super::{seconds, View};
use crate::{controls::PowersMenu, mission::Mission};

impl View {
    pub(super) fn body_power_rows(
        &self,
        game: &Mission,
        menu: PowersMenu,
        entries: &mut Vec<String>,
        details: &mut Vec<String>,
    ) {
        let tr = |ko, en| self.language.text(ko, en);
        let w = &game.world;
        let data = w.map().catalog();
        for id in w.split_powers() {
            let chosen = entries.len() == menu.index;
            let name = self.language.mutation_name(data, id);
            entries.push(format!("{}  {name}", tr("사용", "Use")));
            if !chosen {
                continue;
            }
            if id == "BARBS" {
                details.push(
                    tr(
                        "4칸 안의 대상에게 가시를 쏩니다. -60 kcal",
                        "Fire a quill within 4 squares. -60 kcal",
                    )
                    .into(),
                );
                details.push(tr(", ; 대상  hjklun 조준", ", ; targets  hjklun aim").into());
                details.push(match menu.barb_target(w) {
                    Some(p) => {
                        let name = if !w.can_see(p) {
                            tr("미확인", "Unseen")
                        } else if let Some(npc) = w.npc_at(p) {
                            self.language.resident_name(w, &npc.name)
                        } else {
                            w.monsters()
                                .iter()
                                .find(|m| m.position == p && w.can_see_monster(m))
                                .map_or(tr("지면", "Ground"), |m| self.live_monster(game, m).2)
                        };
                        format!("{} {name} ({},{})", tr("대상", "Target"), p.x, p.y)
                    }
                    None => tr("대상이 없습니다.", "No target.").into(),
                });
            } else {
                details.push(
                    tr(
                        "새 슬라임을 낳습니다. -240 kcal 갈증 +40",
                        "Birth a slimespring. -240 kcal, thirst +40",
                    )
                    .into(),
                );
            }
            details.push(if w.body_power_ready(id) {
                format!("{} {}s", tr("소요", "Use"), seconds(100))
            } else {
                tr(
                    "너무 배고프거나 목말라 쓸 수 없습니다.",
                    "Too hungry or thirsty to use it.",
                )
                .into()
            });
        }
    }
}
