//! Inspect a method and its alternatives without committing any work.
use super::{fit_name, seconds, Language, Session, View, AMBER, DANGER, MINT, RUST, WATER};
use crt_core::{
    crafting::{fault_left, GunMaintenance, ItemWork, RecipeCatalog},
    World,
};
use std::borrow::Cow;

const DUSTY: &str = "fault_gun_clogged";

impl Language {
    /// `item` is the name of the mended item, for a message from the data.
    pub(crate) fn maintenance_label<'a>(
        self,
        recipes: Option<&'a RecipeCatalog>,
        method: &GunMaintenance,
        done: bool,
        item: &str,
    ) -> Cow<'a, str> {
        use GunMaintenance::*;
        Cow::Borrowed(match (method, done) {
            (Eject, false) => self.text("탄피 제거", "Eject spent casing"),
            (Eject, true) => self.text("탄피 배출 완료", "Casing ejected"),
            (Clean, false) => self.text("총기 청소", "Clean gun"),
            (CleanBlackpowder, false) => {
                self.text("흑색화약 검댕 청소", "Clean blackpowder fouling")
            }
            (Clean | CleanBlackpowder, true) => self.text("총기 세척 완료", "Gun cleaned"),
            (CleanAndLube, false) => self.text("총기 청소 및 기름칠", "Clean gun and lubricate"),
            (CleanBlackpowderAndLube, false) => {
                self.text("흑색화약 세척과 윤활", "Clean blackpowder and lubricate")
            }
            (CleanAndLube | CleanBlackpowderAndLube, true) => {
                self.text("세척과 윤활 완료", "Cleaned and lubricated")
            }
            (Lubricate, false) => self.text("기름칠", "Lubricate"),
            (Lubricate, true) => self.text("윤활 완료", "Lubricated"),
            // BN's obsolete "Dusty" has its own Korean words.
            (m @ Other { .. }, false) if m.fault() == DUSTY && self.korean() => "먼지 닦기",
            (m @ Other { .. }, true) if m.fault() == DUSTY && self.korean() => "먼지 닦기 완료",
            (Other { method: id, .. }, _) => {
                let Some(data) = recipes.and_then(|r| r.fault_method(method)) else {
                    return Cow::Owned(id.clone());
                };
                return if done {
                    let template = self.translate_block(&data.success, None);
                    Cow::Owned(crate::translate::format_printf(&template, &[item]))
                } else {
                    Cow::Owned(self.translate_inline_owned(&data.name, None, None, None))
                };
            }
        })
    }

    /// What a method from the data does, and the faults that it changes.
    fn fault_effect(
        self,
        recipes: &RecipeCatalog,
        method: &GunMaintenance,
        needs_no_lube: bool,
    ) -> Option<String> {
        let data = recipes.fault_method(method)?;
        let mut text = if method.fault() == DUSTY && self.korean() {
            "먼지는 사격에 영향을 주지 않습니다. 폐지된 결함입니다.".into()
        } else {
            self.translate_block(&data.description, None)
        };
        let left = fault_left(data.turns_into.as_deref(), needs_no_lube);
        if let Some(next) =
            left.map(|id| self.translate_inline_owned(fault_name(recipes, id), None, None, None))
        {
            text = format!("{} {next}. {text}", self.text("이후:", "Leaves:"));
        }
        if let Some(other) = data
            .also_mends
            .as_deref()
            .map(|id| self.translate_inline_owned(fault_name(recipes, id), None, None, None))
        {
            text = format!("{} {other}. {text}", self.text("함께 해소:", "Also mends:"));
        }
        Some(text)
    }
}

impl View {
    pub(super) fn maintenance_panel(
        &self,
        session: &Session,
        method: &GunMaintenance,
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
        let target_name = self.instance_name(&session.mission, target);
        let mut lines = vec![self.paint(
            RUST,
            line(&format!(
                "{}  #{id}  {target_name}",
                tr("총기 정비", "GUN MAINTENANCE")
            )),
        )];
        let recipes = session.mission.recipes();
        let selected = options
            .iter()
            .position(|(m, _)| m == method)
            .expect("selected method");
        // Keep five rows below the list for the requirements and the keys.
        let room = usize::from(rows).saturating_sub(15).max(3);
        let first = (selected + 1)
            .saturating_sub(room)
            .min(options.len().saturating_sub(room));
        for (i, (m, service)) in options.iter().enumerate().skip(first).take(room) {
            let left = world.work_remaining(id, ItemWork::Maintain(m.clone()));
            let marker = if m == method { ">" } else { " " };
            let name = self.language.maintenance_label(recipes, m, false, "");
            let time = seconds(u64::from(left.unwrap_or(service.moves)));
            let text = line(&format!("{marker} {}  {time}s  {name}", i + 1));
            lines.push(if m == method {
                self.paint(AMBER, text)
            } else {
                text
            });
        }
        let service = options[selected].1;
        let custom = matches!(method, GunMaintenance::Other { .. })
            .then(|| {
                let flags = &world.item_definition(target.kind)?.flags;
                let dry = flags.contains("NEEDS_NO_LUBE");
                self.language.fault_effect(recipes?, method, dry)
            })
            .flatten();
        let effect = if let Some(text) = &custom {
            text.as_str()
        } else if service.turns_unlubricated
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
        } else if *method == GunMaintenance::Eject {
            tr("탄약은 그대로 유지됩니다.", "Live ammunition stays loaded.")
        } else {
            tr(
                "총기 손상도는 변하지 않습니다.",
                "Gun damage stays unchanged.",
            )
        };
        lines.push(line(effect));
        if let Some(part) = fitted_fault(world, id, method.fault()) {
            let name = self.item(&session.mission, part).1;
            lines.push(line(&format!("{} {name}", tr("부착물:", "On the mod:"))));
        }
        let readiness = match world.gun_maintenance_preview(id, method.clone()) {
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
        let req = self.language.requirement_rows(
            world.map().catalog(),
            &service.requirements,
            &service.skills,
            1,
        );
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

/// The part that has the fault, if the gun itself does not.
fn fitted_fault(world: &World, gun: u64, fault: &str) -> Option<crt_core::Item> {
    if !world.gun_upkeep() || world.faults_of(gun).contains(fault) {
        return None;
    }
    let mut parts = world.gun_mods(gun);
    parts
        .find(|&(part, _)| world.faults_of(part).contains(fault))
        .map(|(_, kind)| kind)
}

fn fault_name<'a>(recipes: &'a RecipeCatalog, id: &'a str) -> &'a str {
    recipes.fault(id).map_or(id, |f| f.name.as_str())
}
