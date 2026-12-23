//! Inspect a method and its alternatives without committing any work.
use super::{fit_name, seconds, Language, Session, View, AMBER, DANGER, MINT, RUST, WATER};
use crt_core::crafting::{GunMaintenance, ItemWork};

impl Language {
    pub(super) fn maintenance_label(self, method: GunMaintenance, done: bool) -> &'static str {
        use GunMaintenance::*;
        match (method, done) {
            (Eject, false) => self.text("탄피 배출", "Eject spent casing"),
            (Eject, true) => self.text("탄피 배출 완료", "Casing ejected"),
            (Clean, false) => self.text("총기 세척", "Clean gun"),
            (CleanBlackpowder, false) => {
                self.text("흑색화약 찌꺼기 세척", "Clean blackpowder fouling")
            }
            (Clean | CleanBlackpowder, true) => self.text("총기 세척 완료", "Gun cleaned"),
            (CleanAndLube, false) => self.text("총기 세척과 윤활", "Clean gun and lubricate"),
            (CleanBlackpowderAndLube, false) => {
                self.text("흑색화약 세척과 윤활", "Clean blackpowder and lubricate")
            }
            (CleanAndLube | CleanBlackpowderAndLube, true) => {
                self.text("세척과 윤활 완료", "Cleaned and lubricated")
            }
            (Lubricate, false) => self.text("윤활", "Lubricate"),
            (Lubricate, true) => self.text("윤활 완료", "Lubricated"),
            (Wipe, false) => self.text("먼지 닦기", "Wipe clean"),
            (Wipe, true) => self.text("먼지 닦기 완료", "Wiped clean"),
        }
    }
}

impl View {
    pub(super) fn maintenance_panel(
        &self,
        session: &Session,
        method: GunMaintenance,
        offset: usize,
        width: usize,
        rows: u16,
    ) -> Vec<String> {
        let tr = |ko, en| self.language.text(ko, en);
        let line = |text: &str| format!("  {}", fit_name(text, width));
        let world = &session.mission.world;
        let id = session.menu.id.expect("selected gun");
        let options = world.gun_maintenance_options(id);
        let target = world.instance(id).expect("selected gun");
        let mut lines = vec![self.paint(
            RUST,
            line(&format!(
                "{}  #{id}  {}",
                tr("총기 정비", "GUN MAINTENANCE"),
                world.item_id(target.kind)
            )),
        )];
        for (i, &(m, service)) in options.iter().enumerate() {
            let left = world.work_remaining(id, ItemWork::Maintain(m));
            let marker = if m == method { ">" } else { " " };
            let name = self.language.maintenance_label(m, false);
            let time = seconds(u64::from(left.unwrap_or(service.moves)));
            let text = line(&format!("{marker} {}  {time}s  {name}", i + 1));
            lines.push(if m == method {
                self.paint(AMBER, text)
            } else {
                text
            });
        }
        let service = options
            .iter()
            .find(|(m, _)| *m == method)
            .expect("selected method")
            .1;
        let effect = if service.turns_unlubricated
            && !world
                .item_definition(target.kind)
                .expect("gun")
                .flags
                .contains("NEEDS_NO_LUBE")
        {
            tr(
                "세척 후 윤활이 필요합니다.",
                "Requires lubrication after cleaning.",
            )
        } else if service.also_lubricates {
            tr("기존 윤활 부족도 해소합니다.", "Also restores lubrication.")
        } else if method == GunMaintenance::Eject {
            tr("탄약은 그대로 유지됩니다.", "Live ammunition stays loaded.")
        } else if method == GunMaintenance::Wipe {
            tr(
                "먼지는 사격에 영향을 주지 않습니다.",
                "Dust does not affect shooting.",
            )
        } else {
            tr(
                "총기 손상도는 변하지 않습니다.",
                "Gun damage stays unchanged.",
            )
        };
        lines.push(line(effect));
        let readiness = match world.gun_maintenance_preview(id, method) {
            Ok(_) => self.paint(MINT, line(tr("정비 가능", "Ready for maintenance"))),
            Err(reason) => {
                let text = match reason.to_string().as_str() {
                    "insufficient maintenance skill" => {
                        tr("정비 기술이 부족합니다.", "Insufficient maintenance skill.")
                    }
                    "return to the item work site" => tr(
                        "작업을 시작한 칸으로 돌아가세요.",
                        "Return to the original work site.",
                    ),
                    _ => tr(
                        "가까운 곳에 필요한 도구나 재료가 없습니다.",
                        "Missing accessible tools or materials.",
                    ),
                };
                self.paint(DANGER, line(text))
            }
        };
        lines.push(readiness);
        let req = self
            .language
            .requirement_rows(&service.requirements, &service.skills, 1);
        if req.is_empty() {
            lines.push(line(tr(
                "필요한 도구·재료 없음",
                "No tools or materials needed",
            )));
        } else {
            lines.push(self.paint(
                WATER,
                line(&format!(
                    "{}  {}/{}",
                    tr(
                        "A/D 조건 · 같은 번호는 대체 가능",
                        "A/D needs · same number = alternatives"
                    ),
                    offset + 1,
                    req.len()
                )),
            ));
            let page = (rows as usize).saturating_sub(lines.len() + 7).max(1);
            for row in req.iter().skip(offset).take(page) {
                lines.push(line(row));
            }
        }
        lines.push(self.paint(
            AMBER,
            line(tr(
                "W/S 선택   . 정비·계속 (최대 10분)",
                "W/S select   . work / resume up to 10 min",
            )),
        ));
        lines.push(line(tr(
            "L 목록   P 저장   R 재시작   Q 종료",
            "L back   P save   R restart   Q quit",
        )));
        lines
    }
}
