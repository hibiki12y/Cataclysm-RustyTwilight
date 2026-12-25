//! The panel of a take-apart job and the line that reports its result.

use crt_core::{Point, Takedown, TakedownBlock, TakedownFailure};

use super::super::{fit_name, seconds, Language, View, AMBER, DANGER, MINT, WATER};
use crate::controls::{Session, TakedownNote};

pub(crate) fn takedown_block_text(block: TakedownBlock, lang: Language) -> &'static str {
    use TakedownBlock::*;
    match block {
        NotPossible => lang.text("해체할 수 없는 대상입니다.", "You cannot take this apart."),
        Quicker => lang.text(
            "더 간단한 해체 방법이 있습니다.",
            "There is a simpler way to take this apart.",
        ),
        UpperFloorUnseen => lang.text("먼저 위층에 가 보세요.", "Visit the floor above first."),
        Held => lang.text(
            "그 자리에 떨어질 수 없는 것이 있습니다.",
            "Something there cannot fall to the floor below.",
        ),
        TooDark => lang.text("너무 어두워 작업할 수 없습니다.", "It is too dark to work."),
    }
}

impl Language {
    pub(super) fn takedown_result(self, note: TakedownNote) -> String {
        match note.failed {
            Some(TakedownFailure::NoBlock) => self
                .text(
                    "해체 실패: 해체할 수 없는 대상입니다.",
                    "Failed: this cannot be taken apart.",
                )
                .into(),
            Some(TakedownFailure::FurnitureAbove) => self
                .text(
                    "해체 실패: 위층에 가구가 있습니다.",
                    "Failed: furniture on the floor above.",
                )
                .into(),
            None => {
                let mut text = format!(
                    "{}{}",
                    self.text("해체 완료: 물건 +", "Taken apart: pieces +"),
                    note.placed
                );
                if note.above > 0 {
                    text.push_str(&format!(
                        "{}{}",
                        self.text(", 위층 +", ", above +"),
                        note.above
                    ));
                }
                if note.lost > 0 {
                    text.push_str(&if self.korean() {
                        format!("  둘 곳이 없어 {}개를 잃었습니다.", note.lost)
                    } else {
                        format!("  No room: {} pieces lost.", note.lost)
                    });
                }
                text
            }
        }
    }
}

impl View {
    pub(super) fn takedown_lines(
        &self,
        session: &Session,
        plan: &Takedown,
        total: usize,
        target: Point,
        cols: u16,
        rows: u16,
    ) -> Vec<String> {
        let game = &session.mission;
        let world = &game.world;
        let menu = &session.homestead;
        let lang = self.language;
        let tr = |ko, en| lang.text(ko, en);
        let width = usize::from(cols.saturating_sub(4));
        let line = |text: &str| format!("  {}", fit_name(text, width));
        let data = world.map().catalog();
        let cell = world.map().at(target).expect("adjacent work site");
        // Completion takes apart what stands there, also when that is a
        // chair on the terrain of the plan. A square that the plan does not
        // fit shows what the plan is for.
        let fits = plan
            .pre_terrain
            .as_ref()
            .map_or(true, |id| *id == cell.terrain.id)
            && plan
                .pre_furniture
                .as_ref()
                .map_or(true, |id| cell.furniture.is_some_and(|f| f.id == *id));
        let block = match (&plan.pre_furniture, &plan.pre_terrain) {
            (Some(id), _) if !fits => data.furniture_takedown(id),
            (None, Some(id)) if !fits => data.terrain_takedown(id),
            _ => match cell.furniture {
                Some(f) => data.furniture_takedown(&f.id),
                None => data.terrain_takedown(&cell.terrain.id),
            },
        };
        let result = match block {
            None => "—",
            Some(b) => match (&b.furniture, &b.terrain) {
                (Some(id), _) => data
                    .furniture(id)
                    .map_or(id.as_str(), |f| lang.terrain_or_furniture_name(f)),
                (None, Some(id)) if id == "t_null" => tr("아래층 지붕", "roof below"),
                (None, Some(id)) => data
                    .terrain(id)
                    .map_or(id.as_str(), |t| lang.terrain_or_furniture_name(t)),
                (None, None) => tr("빈 바닥", "bare floor"),
            },
        };
        let title = lang.named(data, crt_core::Named::Construction, &plan.id);
        let mut lines = vec![
            self.paint(
                AMBER,
                line(&format!("J/K {}/{total}   {title}", menu.index + 1)),
            ),
            line(&format!(
                "{}s  →  {result}",
                seconds(u64::from(world.construction_time(plan.duration_moves)))
            )),
        ];
        let recipes = game.recipes().expect("settlement recipes");
        let skills = &game.training().expect("construction skills").skills;
        // The client refuses work that would cut a way, which the rules of
        // the world do not know about.
        let ready = world
            .construction_preview(target, &plan.id, skills, recipes)
            .and_then(|_| {
                if game.levels_enabled() {
                    game.check_takedown_passages(target)?;
                }
                Ok(())
            });
        lines.push(match ready {
            Ok(_) if world.takedown_warning(target).is_some() => self.paint(
                AMBER,
                line(tr(
                    "위층 가구를 먼저 치우지 않으면 실패합니다.",
                    "Fails while furniture is on the floor above.",
                )),
            ),
            Ok(_) => self.paint(MINT, line(tr("해체 가능", "Ready to take apart"))),
            Err(error) => {
                let text = match error.downcast_ref::<TakedownBlock>() {
                    Some(&block) => takedown_block_text(block, lang),
                    None => lang.build_problem(&error.to_string()),
                };
                self.paint(DANGER, line(text))
            }
        });
        let ranges = block.map_or_else(Vec::new, |b| b.ranges(data));
        let pieces = if ranges.is_empty() {
            tr("나오는 물건이 없습니다.", "It yields nothing.").to_owned()
        } else {
            let data = world.map().catalog();
            let names: Vec<_> = ranges
                .iter()
                .map(|(id, lo, hi)| {
                    let name = lang.item_name_by_id(data, id);
                    if lo == hi {
                        format!("{name} {lo}")
                    } else {
                        format!("{name} {lo}–{hi}")
                    }
                })
                .collect();
            format!("{}{}", tr("나오는 물건: ", "Pieces: "), names.join("  "))
        };
        let Ok(req) = recipes.resolve(&plan.requirements) else {
            lines.push(line(&pieces));
            return lines;
        };
        let mut details = lang.requirement_rows(world.map().catalog(), &req, &plan.skills, 1);
        if details.is_empty() {
            lines.push(line(&pieces));
            return lines;
        }
        details.insert(0, pieces);
        lines.push(self.paint(
            WATER,
            line(&format!(
                "A/D {}/{}   {}",
                menu.detail + 1,
                details.len(),
                tr("각 묶음마다 한 가지 필요", "One option required per group")
            )),
        ));
        for detail in details
            .iter()
            .skip(menu.detail)
            .take(usize::from(rows.saturating_sub(18)))
        {
            lines.push(line(detail));
        }
        lines
    }
}
