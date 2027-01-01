//! Six main health pools share one set of keys with replay. Eyes use head HP.

use crt_core::{BodyPart, Point, UseRule, World, MOVES_PER_TURN};
use unicode_width::UnicodeWidthStr;

use super::{fit_name, seconds, View, AMBER, DANGER, DIM, MINT, PALE, RUST, WATER};
use crate::controls::{treatment_choices, Session};
use crate::mission::Mission;

/// Pad before colorizing so that Korean headings align with the same rows
/// as English, even for a five-digit maximum HP and bleeding intensity.
fn columns(prefix: &str, cells: [&str; 7]) -> String {
    let mut row = format!(" {prefix}");
    for (cell, width) in cells.into_iter().zip([8usize, 11, 5, 4, 8, 6, 4]) {
        row.push(' ');
        row.push_str(&" ".repeat(width.saturating_sub(cell.width())));
        row.push_str(cell);
    }
    row
}

impl View {
    pub(super) fn injury_summary(&self, game: &Mission, cols: u16) -> String {
        let tr = |ko, en| self.language.text(ko, en);
        let injuries = game.world.injuries().expect("injury display enabled");
        let mut bleed = 0_u32;
        let mut fractures = 0_u8;
        let mut infected = 0_u8;
        let mut bites = 0_u8;
        for (_, state) in injuries.parts() {
            bleed += u32::from(state.bleeding);
            fractures += u8::from(state.fractured);
            infected += u8::from(state.infected);
            bites += u8::from(state.bitten);
        }
        let mut status = format!(
            "  {} {}   {} {bleed}   {} {}",
            tr("고통", "Pain"),
            injuries.pain(),
            tr("출혈", "Bleed"),
            tr("속도", "Speed"),
            game.world.speed()
        );
        for (label, count) in [
            (tr("물림", "Bite"), bites),
            (tr("골절", "Break"), fractures),
            (tr("감염", "Inf"), infected),
        ] {
            if count > 0 {
                status.push_str(&format!("  {label} {count}"));
            }
        }
        if status.width() > usize::from(cols) {
            status = status.replace("  ", " ");
        }
        if let Some(part) = injuries.treatment_target().or(game.world.last_treated()) {
            let state = injuries.part(part);
            let limb = format!(
                "   {} {}/{}",
                self.language.body_part(part),
                state.hp,
                state.max_hp
            );
            if status.width() + limb.width() <= usize::from(cols) {
                status.push_str(&limb);
            }
        }
        if let Some(hint) = self.weather_hint(
            &game.world,
            usize::from(cols).saturating_sub(status.width()),
        ) {
            status.push_str(&hint);
        }
        let color = if bleed > 0 || infected > 0 {
            DANGER
        } else if injuries.pain() > 0 || fractures > 0 || bites > 0 {
            AMBER
        } else {
            MINT
        };
        self.paint(color, fit_name(&status, usize::from(cols)))
    }

    pub(super) fn paused_clock(&self, game: &Mission) -> String {
        let campaign_like = game.encounter.is_some() || game.campaign.is_some();
        if campaign_like && !game.world.shows_exact_time() {
            return format!("  {}", self.health(game));
        }
        let (label, moves) = if campaign_like {
            (
                self.language.text("경과", "Elapsed"),
                game.world.elapsed_moves(),
            )
        } else {
            (
                self.language.text("남은 시간", "Time left"),
                game.remaining(),
            )
        };
        format!("  {}    {label} {}s", self.health(game), seconds(moves))
    }

    pub(super) fn treatment_panel(&self, session: &Session, cols: u16) -> Vec<String> {
        let game = &session.mission;
        let world = &game.world;
        let injuries = world
            .injuries()
            .expect("treatment requires injury tracking");
        let tr = |ko, en| self.language.text(ko, en);
        let width = usize::from(cols.saturating_sub(4));
        let line = |s: &str| format!("  {}", fit_name(s, width));
        let rule = self.paint(DIM, line(&"─".repeat(width.min(67))));
        let count = world.bandage_count();
        let d_count = world.disinfectant_count();
        let disinfect = session.treat_disinfect && d_count > 0;
        let disinfectant = world.disinfectant_choice();
        let here = world.player();
        // The bandages of the use menu, in games that play BN's remedies.
        let bandages = world
            .treats_wounds()
            .then(|| world.bandage_action())
            .flatten();
        let recommended = if disinfect {
            disinfectant.and_then(|(_, _, _, action)| world.remedy_choice(&action.rule))
        } else {
            match bandages {
                Some(action) => world.remedy_choice(&action.rule),
                None => injuries.treatment_target(),
            }
        };
        let step = |running| {
            let moves = world.movement_cost(MOVES_PER_TURN, false, running);
            seconds(u64::from(world.elapsed_cost(moves)))
        };
        let running = if world.is_running() || world.can_run() {
            format!("{}s", step(true))
        } else {
            tr("불가", "N/A").to_owned()
        };
        let mut lines = vec![
            self.paint(
                RUST,
                line(&if disinfect {
                    format!(
                        "{}  @{},{}   {} × {d_count}   {}",
                        tr("부위별 소독", "DISINFECT WOUNDS"),
                        here.x,
                        here.y,
                        tr("소독", "Disinf."),
                        tr("일시 정지", "PAUSED")
                    )
                } else {
                    format!(
                        "{}  @{},{}   {} × {count}   {}",
                        tr("부위별 치료", "TREAT WOUNDS"),
                        here.x,
                        here.y,
                        tr("붕대", "Bandages"),
                        tr("일시 정지", "PAUSED")
                    )
                }),
            ),
            line(&format!(
                "{} {}   {} {}   {} {}s   {} {running}",
                tr("고통", "Pain"),
                injuries.pain(),
                tr("속도", "Speed"),
                world.speed(),
                tr("걷기", "Walk"),
                step(false),
                tr("달리기", "Run"),
            )),
        ];
        lines.extend([
            rule.clone(),
            self.paint(
                DIM,
                columns(
                    " #",
                    [
                        tr("부위", "Part"),
                        "HP",
                        tr("출혈", "Bleed"),
                        tr("물림", "Bite"),
                        tr("골절", "Fracture"),
                        tr("감염", "Infect"),
                        tr("붕대", "Wrap"),
                    ],
                ),
            ),
        ]);
        for (key, part) in treatment_choices() {
            let state = injuries.part(part);
            let marker = if recommended == Some(part) { '>' } else { ' ' };
            let flag = |value| if value { "✓" } else { "-" };
            let label = if part == BodyPart::Head {
                tr("머리·눈", "Head/eye")
            } else {
                self.language.body_part(part)
            };
            let row = columns(
                &format!("{marker}{key}"),
                [
                    label,
                    &format!("{}/{}", state.hp, state.max_hp),
                    &state.bleeding.to_string(),
                    flag(state.bitten),
                    if world.splinted(part) && state.fractured {
                        tr("부목", "Splint")
                    } else {
                        flag(state.fractured)
                    },
                    flag(state.infected),
                    match (state.bandaged, state.disinfected_seconds > 0) {
                        (true, true) => "BD",
                        (true, false) if world.treats_wounds() => "B",
                        (false, true) => "D",
                        (dressed, _) => flag(dressed),
                    },
                ],
            );
            let color = if state.bleeding > 0 || state.infected || state.fractured {
                DANGER
            } else if state.needs_treatment() {
                AMBER
            } else if state.bandaged || state.disinfected_seconds > 0 {
                MINT
            } else {
                PALE
            };
            lines.push(self.paint(color, row));
        }
        lines.push(rule);
        if let Some((_, _, kind, action)) = disinfectant.filter(|_| disinfect) {
            if let UseRule::Heal(heal) = &action.rule {
                let cost = world.remedy_elapsed_cost(kind, action).unwrap_or_default();
                lines.push(self.paint(
                    WATER,
                    line(&format!(
                        "{} {}s   {} {}%   {} {}",
                        tr("치료 시간", "Time"),
                        seconds(u64::from(cost)),
                        tr("교상 치료", "Cure bite"),
                        heal.bite.ppm / 10_000,
                        tr("소독 강도", "Level"),
                        heal.disinfect.at(world.skill("firstaid"))
                    )),
                ));
                lines.push(self.paint(MINT, line(&self.dressing_line(world, recommended))));
                lines.push(line(&format!(
                    "{}: {}",
                    tr("소독품", "Remedy"),
                    self.item(game, kind).1
                )));
            }
        } else if let Some(UseRule::Heal(heal)) = bandages.map(|action| &action.rule) {
            let cost = world.treatment_cost().unwrap_or_default();
            lines.push(self.paint(
                WATER,
                line(&format!(
                    "{} {}s   {} {}%   {} {}",
                    tr("치료 시간", "Time"),
                    seconds(u64::from(cost)),
                    tr("지혈", "Stop bleed"),
                    heal.bleed.ppm / 10_000,
                    tr("붕대 강도", "Level"),
                    heal.bandage.at(world.skill("firstaid"))
                )),
            ));
            lines.push(self.paint(MINT, line(&self.dressing_line(world, recommended))));
            lines.push(line(tr(
                "다른 치료품: 물품 사용 목록",
                "Other remedies: use item list",
            )));
        } else if let (Some(treatment), Some(cost)) =
            (world.bandage_treatment(), world.treatment_cost())
        {
            let duration = seconds(u64::from(cost));
            lines.push(self.paint(
                WATER,
                line(&format!(
                    "{} {duration}s   {} {}%   {} {}",
                    tr("치료 시간", "Time"),
                    tr("지혈", "Stop bleed"),
                    treatment.bleed_percent,
                    tr("붕대 강도", "Level"),
                    treatment.level
                )),
            ));
            let span = if treatment.duration_seconds % 3600 == 0 {
                format!("{}h", treatment.duration_seconds / 3600)
            } else {
                format!("{}s", treatment.duration_seconds)
            };
            lines.push(line(&format!(
                "{} {span}   {} {}%   {} {}%",
                tr("지속 시간", "Duration"),
                tr("교상 치료", "Cure bite"),
                treatment.bite_percent,
                tr("감염 치료", "Cure infection"),
                treatment.infect_percent,
            )));
            // The immediate HP gain can be zero. Show the current, decaying
            // recovery rate separately from the effect of applying another wrap.
            let active = world
                .last_treated()
                .map(|part| (part, injuries.part(part)))
                .filter(|(_, state)| state.bandaged)
                .or_else(|| injuries.parts().find(|(_, state)| state.bandaged));
            if let Some((part, state)) = active {
                let left = state.bandage_seconds;
                let rate = world.bandage_rate(part);
                lines.push(self.paint(
                    MINT,
                    line(&format!(
                        "{}  {} {:02}:{:02}:{:02}  +{}.{:02} {}",
                        self.language.body_part(part),
                        tr("붕대 남은 시간", "Wrap left"),
                        left / 3600,
                        left / 60 % 60,
                        left % 60,
                        rate / 100,
                        rate % 100,
                        tr("HP/일", "HP/day")
                    )),
                ));
            }
        }
        let hint = if let Some(part) = recommended {
            let healing = if disinfect {
                disinfectant.map_or(0, |(_, _, _, action)| world.remedy_healing(action, part))
            } else {
                world.treatment_healing(part)
            };
            let state = injuries.part(part);
            let mut hint = format!(
                "> {} {}   {} +{healing} HP",
                tr("추천", "Suggested"),
                self.language.body_part(part),
                tr("즉시 회복", "Immediate")
            );
            let timer = if state.bleed_seconds > 0 {
                Some((tr("출혈 남은 시간", "Bleed left"), state.bleed_seconds))
            } else if state.wound_seconds > 0 {
                Some((tr("상처 경과", "Wound age"), state.wound_seconds))
            } else {
                None
            };
            if let Some((label, n)) = timer {
                let extra = format!("   {label} {n}s");
                if hint.width() + extra.width() <= width {
                    hint.push_str(&extra);
                }
            }
            hint
        } else if disinfect {
            tr(
                "소독이 필요한 부위가 없습니다.",
                "No part needs disinfection.",
            )
            .to_owned()
        } else {
            tr("치료가 필요한 부위가 없습니다.", "No part needs treatment.").to_owned()
        };
        lines.push(self.paint(AMBER, line(&hint)));
        let near = |p: Point| p.x.abs_diff(here.x).max(p.y.abs_diff(here.y)) <= 2;
        let hostile_near = world.monsters().iter().any(|m| {
            near(m.position)
                && world.can_see_monster(m)
                && world.monster_attitude(m) == crt_core::MonsterAttitude::Attack
        }) || world.npcs().any(|n| {
            n.alive()
                && n.hostile
                && n.zone == world.active_zone()
                && near(n.position)
                && world.can_see(n.position)
        });
        let active_count = if disinfect { d_count } else { count };
        // Reuse the existing bottom warning slot so 56x21 never overflows,
        // and keep the empty-bandage prompt intact when `count == 0`.
        lines.push(if hostile_near && active_count > 0 {
            self.paint(
                DANGER,
                line(tr(
                    "경고: 적 근접! 치료 중 공격받을 수 있습니다.",
                    "Warning: hostile nearby! Attack risk if treating.",
                )),
            )
        } else {
            line(if active_count == 0 && !disinfect && d_count > 0 {
                tr(
                    "붕대가 없습니다. D 키로 소독품을 쓰세요.",
                    "No bandages left. Press D to disinfect.",
                )
            } else if active_count == 0 {
                tr("붕대가 없습니다.", "No bandages left.")
            } else {
                tr(
                    "치료하는 동안 공격받을 수 있습니다.",
                    "Enemies can attack during treatment.",
                )
            })
        });
        let controls = if d_count > 0 {
            if disinfect {
                let ko = format!("1~6 소독  D 붕대×{count}  F / Esc 취소");
                let en = format!("1-6 disinfect  D wrap×{count}  F / Esc cancel");
                self.language.text(&ko, &en).to_owned()
            } else {
                let ko = format!("1~6 치료  D 소독×{d_count}  F / Esc 취소");
                let en = format!("1-6 treat  D disinf.×{d_count}  F / Esc cancel");
                self.language.text(&ko, &en).to_owned()
            }
        } else {
            tr(
                "1~6 부위 선택   F / Esc 취소",
                "1-6 treat a part   F / Esc cancel",
            )
            .to_owned()
        };
        lines.push(line(&controls));
        lines.push(line(tr(
            "P 저장   R 재시작   Q 종료",
            "P save   R restart   Q quit",
        )));
        lines
    }

    /// Time and rate of the dressings on the marked part, else on the first
    /// part that has one.
    fn dressing_line(&self, world: &World, marked: Option<BodyPart>) -> String {
        let tr = |ko, en| self.language.text(ko, en);
        let injuries = world.injuries().expect("injuries");
        let dressed = |part: BodyPart| {
            let state = injuries.part(part);
            state.bandaged || state.disinfected_seconds > 0
        };
        let Some(part) = marked
            .filter(|&part| dressed(part))
            .or_else(|| BodyPart::MAIN.into_iter().find(|&part| dressed(part)))
        else {
            return tr("붕대와 소독 없음", "No dressing yet").to_owned();
        };
        let state = injuries.part(part);
        let bandage = state.bandaged.then_some(state.bandage_seconds);
        let disinfect = (state.disinfected_seconds > 0).then_some(state.disinfected_seconds);
        let rate = world.medicine_per_day_x100(part).unwrap_or_default();
        let clock =
            |left: u32| format!("{:02}:{:02}:{:02}", left / 3600, left / 60 % 60, left % 60);
        let mut text = self.language.body_part(part).to_owned();
        for (label, left) in [
            (tr("붕대", "Wrap"), bandage),
            (tr("소독", "Disinf."), disinfect),
        ] {
            if let Some(left) = left {
                text.push_str(&format!("  {label} {}", clock(left)));
            }
        }
        text.push_str(&format!(
            "  +{}.{:02} {}",
            rate / 100,
            rate % 100,
            tr("HP/일", "HP/day")
        ));
        text
    }
}
