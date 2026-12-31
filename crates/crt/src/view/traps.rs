//! Only display the trap identified by a real detection, trigger or disarm.
use super::{fit_name, Language, Mission, Place, View, AMBER, DANGER, MINT};
use crt_core::{Trap, TrapOutcome};

impl Language {
    pub(crate) fn trap_name(self, trap: &Trap) -> &str {
        let name = if trap.name.is_empty() {
            trap.id.as_str()
        } else {
            trap.name.as_str()
        };
        if let Some(found) = self.lookup_inline(name, None, None) {
            return found;
        }
        let ko = match trap.id.as_str() {
            "tr_bubblewrap" => "에어캡",
            "tr_glass" => "유리 조각",
            "tr_cot" => "간이침대",
            "tr_funnel" => "깔때기",
            "tr_makeshift_funnel" => "급조 깔때기",
            "tr_rollmat" => "깔개",
            "tr_fur_rollmat" => "모피 깔개",
            "tr_beartrap" => "곰덫",
            "tr_beartrap_buried" => "묻힌 곰덫",
            "tr_nailboard" => "못 박힌 판자",
            "tr_caltrops" => "마름쇠",
            "tr_caltrops_glass" => "유리 마름쇠",
            "tr_tripwire" => "발목걸이 줄",
            "tr_can_alarm" => "깡통 경보기",
            "tr_crossbow" => "석궁 함정",
            "tr_shotgun_2" => "쌍열 산탄총 함정",
            "tr_shotgun_1" => "산탄총 함정",
            "tr_engine" => "회전 칼날 모터",
            "tr_blade" => "회전 칼날",
            "tr_landmine" => "지뢰",
            "tr_landmine_buried" => "묻힌 지뢰",
            "tr_telepad" => "순간이동 발판",
            "tr_goo" => "점액 구덩이",
            "tr_dissector" => "해부기",
            "tr_sinkhole" => "싱크홀",
            "tr_pit" => "구덩이",
            "tr_spike_pit" => "가시 구덩이",
            "tr_lava" => "용암",
            "tr_portal" => "일렁이는 차원문",
            "tr_ledge" | "tr_temple_flood" => "낭떠러지",
            "tr_boobytrap" => "부비트랩",
            "tr_glass_pit" => "유리 구덩이",
            "tr_leather_funnel" => "가죽 깔때기",
            "tr_birchbark_funnel" => "자작나무 껍질 깔때기",
            "tr_downspout_funnel" => "빗물받이",
            "tr_metal_funnel" => "금속 깔때기",
            "tr_firewood_source" => "장작 더미",
            "tr_practice_target" => "연습용 과녁",
            "tr_unfinished_construction" => "미완성 건축물",
            "tr_raincatcher" => "빗물 수집기",
            "tr_tripwire_incendiary" => "소이 인계철선",
            "tr_tripwire_acid" => "산성 인계철선",
            "tr_tripwire_shock" => "전기 인계철선",
            "tr_snare_spear" => "창 올가미",
            "tr_mine_incendiary" => "소이 지뢰",
            "tr_mine_incendiary_buried" => "묻힌 소이 지뢰",
            "tr_emp" => "EMP 함정",
            "tr_sprinkler" => "스프링클러",
            "tr_manhack_hatch" => "맨핵 출입구",
            "tr_tesla_wire" => "테슬라 전선",
            _ => self.creation_fallback("trap", name, false),
        };
        self.text(ko, name)
    }
}

impl View {
    pub(super) fn trap_feedback(&self, game: &Mission, place: impl Into<Place>) -> Option<String> {
        self.trap_event_feedback(game, game.world.trap_event()?, place)
    }

    pub(super) fn trap_event_feedback(
        &self,
        game: &Mission,
        event: &crt_core::TrapEvent,
        place: impl Into<Place>,
    ) -> Option<String> {
        let place = place.into();
        let width = place.width();
        use TrapOutcome::*;
        let trap = game.world.map().catalog().trap(&event.id)?;
        let tr = |ko, en| self.language.text(ko, en);
        let (mut color, what) = match event.outcome {
            Spotted => (AMBER, tr("함정 발견", "Spotted")),
            Avoided => (MINT, tr("함정 회피", "Avoided")),
            Triggered if event.monster.is_some() => {
                (AMBER, tr("몬스터가 발동", "Monster triggered"))
            }
            Triggered => (DANGER, tr("함정 발동", "Triggered")),
            Disarmed => (MINT, tr("해체 성공", "Disarmed")),
            Failed => (AMBER, tr("해체 실패", "Disarm failed")),
            Misfire => (DANGER, tr("해체 중 발동", "Triggered while disarming")),
        };
        let p = event.position;
        let [x, y] = if let Some(zone) = event.zone.as_deref() {
            let [x, y, _] = game.world.zone_map(zone)?.absolute_position(p)?;
            let [ox, oy, _] = game
                .world
                .map()
                .absolute_position(crt_core::Point { x: 0, y: 0 })?;
            [x - ox, y - oy]
        } else {
            [i32::from(p.x), i32::from(p.y)]
        };
        let name = self.language.trap_name(trap);
        let mut text = format!("{what}  {name}  {x},{y}");
        if let Some(effect) = event.effect {
            use crt_core::TrapEffect::*;
            let detail = match effect {
                Teleported => tr("이동", "Teleported"),
                Anchored => tr("차원 고정", "Anchored"),
                NoLanding => tr("착지 불가", "No safe landing"),
                Released => tr("아군 맨핵", "Friendly manhack"),
                NoRoom => tr("공간 부족", "Hatch blocked"),
                Shock => tr("감전", "Shock"),
                NoPower => tr("전력 부족", "No power"),
                Spray { acid: true, .. } => tr("산 분사", "Acid spray"),
                Spray { acid: false, .. } => tr("물 분사", "Water spray"),
                Flooding => tr(
                    "헐거운 타일을 밟아 방에 물이 차오르기 시작합니다!",
                    "A loose tile! Water starts to flood the room.",
                ),
                RockShift => tr(
                    "돌이 움직이며 갈리는 소리가 들립니다",
                    "You hear the grinding of shifting rock.",
                ),
            };
            // The temple traps stay unnamed: the sentence stands alone.
            text = match effect {
                Flooding => detail.to_owned(),
                RockShift => {
                    color = AMBER;
                    detail.to_owned()
                }
                _ => format!("{detail}  {name}  {x},{y}"),
            };
            match effect {
                Shock => text.push_str("  -100 kJ"),
                Spray { charges, .. } => text.push_str(&format!("  -{charges}")),
                _ => {}
            }
        } else if event.recovered > 0 {
            text.push_str(&format!(
                "   {} {}",
                tr("회수", "Recovered"),
                event.recovered
            ));
        } else if event.zone.is_none() && game.world.can_disarm_trap(p) {
            text.push_str(place.keys(tr("   | 방향 Y 해체", "   | dir Y disarm")));
        }
        Some(self.paint(color, fit_name(&text, width)))
    }
}
