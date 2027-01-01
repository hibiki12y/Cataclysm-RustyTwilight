//! Show the exact physical trade row and faction balance before an action.

mod accost;
mod journal;
pub(crate) use journal::{sheet as journal_sheet, JournalSheet};
pub(crate) mod orders;
pub(crate) mod topics;
mod trade;
pub(crate) use trade::TradeSheet;

use super::vehicles::nested_mark;
use super::{
    fit_name, seconds, Language, Place, View, AMBER, DANGER, DIM, MINT, PALE, RUST, WATER,
};
use crate::controls::{AnimalJob, CommunityInput, CommunityMenu, NativeMissionHint, Session};
use crate::mission::Mission;
use crt_core::{
    community::{
        Duty, Goal, LaborKind, NativeObjective, Npc, Objective, Parts, PersonGoal, QuestStatus,
        ResidentEffect, ResidentMood, TrainingBlock, TrainingOffer, TrainingRoute,
    },
    BodyPart, Catalog, Point, World,
};
use unicode_width::UnicodeWidthStr;

/// Only close examination by a skilled survivor gives exact limb health.
pub(crate) fn health(hp: u16, max: u16, precise: bool) -> String {
    if precise {
        return format!("{hp}/{max}");
    }
    let bars = (u32::from(hp) * 5).div_ceil(u32::from(max.max(1))).min(5) as usize;
    format!("{}{}", "|".repeat(bars), ".".repeat(5 - bars))
}

/// Visible equipment and attitude for V and the creature tab in LOOK.
/// A distant observation never lists pocket contents, stock or injuries
/// that need a medical examination.
pub(super) fn describe_resident(world: &World, npc: &Npc, lang: Language) -> String {
    let tr = |ko, en| lang.text(ko, en);
    let mut lines = Vec::new();
    if !world.inattentive() {
        if let Some(parts) = npc.profile().and_then(|p| p.parts.as_ref()) {
            for (part, state) in parts.iter() {
                lines.push(format!(
                    "{} {}",
                    lang.body_part(part),
                    health(state.hp, state.max, false)
                ));
            }
        } else {
            lines.push(format!(
                "{} {}",
                tr("체력", "Health"),
                health(npc.hp, npc.max_hp(), false)
            ));
        }
    }
    lines.extend(resident_gear(world, npc, lang));
    lines.push(resident_attitude(world, npc, lang).to_owned());
    lines.join(" · ")
}

/// The names of what a resident wields and of what they wear.
pub(super) fn resident_outfit(
    world: &World,
    npc: &Npc,
    lang: Language,
) -> (Option<String>, String) {
    let item_name = |&id| {
        world
            .cargo_item(id)
            .map(|it| lang.item_name_of(world, it.kind).to_owned())
    };
    let weapon = npc
        .gear
        .as_ref()
        .and_then(|g| g.weapon.as_ref())
        .and_then(item_name);
    let worn = npc.gear.iter().flat_map(|g| &g.worn);
    (
        weapon,
        worn.filter_map(item_name).collect::<Vec<_>>().join(", "),
    )
}

/// What a resident visibly wields and wears.
pub(super) fn resident_gear(world: &World, npc: &Npc, lang: Language) -> [String; 2] {
    let tr = |ko, en| lang.text(ko, en);
    let none = tr("없음", "Nothing");
    let (weapon, worn) = resident_outfit(world, npc, lang);
    [
        format!(
            "{} {}",
            tr("들고 있는 것:", "Wielding:"),
            weapon.as_deref().unwrap_or(none)
        ),
        format!(
            "{} {}",
            tr("착용:", "Wearing:"),
            if worn.is_empty() { none } else { &worn }
        ),
    ]
}

pub(super) fn resident_attitude(world: &World, npc: &Npc, lang: Language) -> &'static str {
    let tr = |ko, en| lang.text(ko, en);
    if world.inattentive() {
        tr("사람입니다.", "It is a person.")
    } else if matches!(world.resident_mood(npc.id), Some(ResidentMood::Fleeing(_))) {
        tr("당신에게서 도망가려함.", "Is trying to flee from you.")
    } else if npc.hostile {
        tr("당신을 죽이려함.", "Is trying to kill you.")
    } else if world.is_player_ally(npc.id) {
        tr("당신의 친구.", "Is your friend.")
    } else {
        tr("중립적 상태", "Is neutral.")
    }
}

impl Language {
    pub(super) fn dave_reply(self, choice: crt_core::community::DaveReply) -> &'static str {
        use crt_core::community::DaveReply::*;
        match choice {
            Ask => self.text("상자로 뭘 할지 묻기", "Ask about the boxes"),
            Invite => self.text("동행 제안", "Invite Dave along"),
            Promise => self.text("상인에게 부탁하겠다고 약속", "Promise to ask the merchant"),
            Decline => self.text("나중에 결정", "Decide later"),
        }
    }

    /// The wait for new goods, in the two largest units that matter.
    fn next_delivery(self, moves: u64) -> String {
        const MINUTE: u64 = 6_000;
        const HOUR: u64 = 60 * MINUTE;
        let (days, hours) = (moves / (24 * HOUR), moves / HOUR % 24);
        let wait = if days > 0 {
            format!(
                "{days}{} {hours}{}",
                self.text("일", "d"),
                self.text("시간", "h")
            )
        } else if hours > 0 {
            let minutes = moves / MINUTE % 60;
            format!(
                "{hours}{} {minutes}{}",
                self.text("시간", "h"),
                self.text("분", "m")
            )
        } else {
            let minutes = moves.div_ceil(MINUTE).max(1);
            format!("{minutes}{}", self.text("분", "m"))
        };
        format!("{} {wait}", self.text("다음 입고까지", "Next delivery in"))
    }

    fn duty(self, duty: Duty) -> &'static str {
        match duty {
            Duty::Guard => self.text("경비 중", "Guarding"),
            Duty::Follow => self.text("따라감", "Following"),
            Duty::Settled => self.text("정착", "Settled"),
            Duty::Forage => self.text("채집", "Foraging"),
        }
    }

    pub(super) fn labor(self, kind: LaborKind) -> &'static str {
        match kind {
            LaborKind::Sort => self.text("물품 정리", "Sort items"),
            LaborKind::Till => self.text("밭 갈기", "Till plots"),
            LaborKind::ChopTrees => self.text("벌목", "Chop trees"),
            LaborKind::ChopPlanks => self.text("널빤지 제작", "Chop planks"),
            LaborKind::Fish => self.text("낚시하기", "Fish"),
            LaborKind::Mine => self.text("채광", "Mine"),
            LaborKind::Butcher => self.text("시체 해체", "Butcher"),
            LaborKind::Dissect => self.text("해부", "Dissect"),
            LaborKind::Build => self.text("건설", "Build"),
        }
    }

    fn topic(self, input: CommunityInput) -> &'static str {
        use CommunityInput::*;
        match input {
            Talk => self.text("대화하기", "Talk"),
            Dave(choice) => self.dave_reply(choice),
            Persuade => self.text("설득", "Persuade"),
            Intimidate => self.text("위협", "Intimidate"),
            Mission => self.text("의뢰", "Mission"),
            Teach => self.text("배울 수 있는 기술", "Teachable skills"),
            Train => self.text("보상 교습", "Reward lesson"),
            AskTraining => self.text("수업 요청", "Ask for a lesson"),
            PrivateLesson => self.text("개인 수업", "Private lesson"),
            Follow => self.text("동행 요청", "Follow"),
            Guard => self.text("경계 요청", "Guard"),
            Settle => self.text("정착 요청", "Settle"),
            Forage => self.text("채집 요청", "Forage"),
            Work(kind) => self.labor(kind),
            StopWork => self.text("작업 중지", "Stop work"),
            Accept => self.text("의뢰 수락", "Accept mission"),
            Complete => self.text("의뢰 완료", "Complete mission"),
            ClaimVictory => self.text("허위 보고", "False report"),
            Volunteer => self.text("무보수로 완료", "Decline payment"),
            Abandon => self.text("의뢰 포기", "Abandon mission"),
            Buy => self.text("구매", "Buy"),
            Sell => self.text("판매", "Sell"),
            Donate => self.text("식량 기부", "Donate"),
        }
    }

    fn training_block(self, reason: TrainingBlock) -> &'static str {
        match reason {
            TrainingBlock::Driving => self.text("먼저 차를 세우세요.", "Stop driving first."),
            TrainingBlock::Thirst => self.text("교사가 목이 마릅니다.", "Your teacher is thirsty."),
            TrainingBlock::Hunger => self.text("교사가 배고파합니다.", "Your teacher is hungry."),
            TrainingBlock::Fatigue => {
                self.text("교사에게 휴식이 필요합니다.", "Your teacher needs rest.")
            }
            TrainingBlock::Cooldown => self.text("나중에 다시 요청하세요.", "Ask again later."),
            TrainingBlock::Refused => self.text(
                "이미 수업을 거절했습니다.",
                "The teacher has refused to teach you.",
            ),
        }
    }

    fn quest_status(self, status: QuestStatus) -> &'static str {
        match status {
            QuestStatus::Offered => self.text("제안", "Offered"),
            QuestStatus::Active => self.text("진행 중", "Active"),
            QuestStatus::Completed => self.text("완료", "Complete"),
            QuestStatus::Failed => self.text("실패", "Failed"),
        }
    }

    fn animal_goal(self, job: AnimalJob) -> &'static str {
        match job {
            AnimalJob::Wolves => self.text("지정 늑대 처치", "Kill marked wolf"),
            AnimalJob::Unknown => self.text("지정 괴물 처치", "Kill marked beast"),
            AnimalJob::Cats => self.text("지정 고양이 찾기", "Find a marked cat"),
            AnimalJob::Dog => self.text("잃어버린 개 찾기", "Find the lost dog"),
        }
    }

    fn animal_offer(self, job: AnimalJob) -> &'static str {
        match job {
            AnimalJob::Wolves => self.text("지정 늑대 한 마리 처치", "Kill one marked wolf"),
            AnimalJob::Unknown => self.text("지정 괴물 한 마리 처치", "Kill one marked beast"),
            AnimalJob::Cats => self.text(
                "지정 고양이 찾기 · 수락 시 닭장 지급",
                "Find a marked cat · Receive a cage on acceptance",
            ),
            AnimalJob::Dog => self.text(
                "잃어버린 개 찾기 · 수락 시 개 호루라기 지급",
                "Find the lost dog · Receive a dog whistle",
            ),
        }
    }

    pub(super) fn native_mission_goal(self, hint: &NativeMissionHint<'_>, width: usize) -> String {
        let location = |site: &str| match hint.destination() {
            Some([x, y, z]) => format!("{site} OMT ({x},{y}) Z{z:+}  "),
            None => String::new(),
        };
        let city_label = |center| {
            if center {
                self.text("도심", "City center")
            } else {
                self.text("주택", "House")
            }
        };
        let named_hunt = |site: &str, name: &str, slain: usize, total: usize| {
            let mut site = location(site);
            let prefix = self.text("", "Kill ");
            let suffix = format!("{} {slain}/{total}", self.text(" 처치", ""));
            let fixed = prefix.width() + suffix.width();
            // A signed address at the map limit can consume the entire
            // name field. Keep the address and make room for a short name.
            if site.width() + fixed + name.width().min(6) > width {
                site = location("").trim_start().to_owned();
            }
            let space = width.saturating_sub(site.width() + fixed);
            format!("{site}{prefix}{}{suffix}", fit_name(name, space))
        };
        match hint {
            NativeMissionHint::CatCarrier { cage, carried } => {
                if *carried {
                    format!(
                        "{} #{cage} · {}",
                        self.text("고양이 든 닭장", "Cat in cage"),
                        self.text("의뢰인에게 복귀", "Return to the giver")
                    )
                } else {
                    format!(
                        "{} #{cage}",
                        self.text("고양이가 든 닭장 회수", "Retrieve the cat in cage")
                    )
                }
            }
            NativeMissionHint::CatAction { release } => if *release {
                self.text(
                    "닭장에 고양이 있음 · \" E . 방생",
                    "Cat in cage · \" E . Release cat",
                )
            } else {
                self.text(
                    "지정 고양이 인접 · \" E . 포획",
                    "Marked cat adjacent · \" E . Cage cat",
                )
            }
            .into(),
            NativeMissionHint::CatApproach => self
                .text(
                    "닭장을 들고 지정 고양이에게 접근",
                    "Approach a marked cat with a cage",
                )
                .into(),
            NativeMissionHint::DogEscort => self
                .text(
                    "개를 의뢰인에게 데려가기 · 곁에서 이동",
                    "Lead the dog back to the giver · Stay close",
                )
                .into(),
            NativeMissionHint::AnimalReady(job) => match job {
                AnimalJob::Wolves => {
                    self.text("늑대 처치 · 보고 가능", "Wolf killed · Report ready")
                }
                AnimalJob::Unknown => {
                    self.text("괴물 처치 · 보고 가능", "Monster killed · Report ready")
                }
                AnimalJob::Cats => self.text(
                    "고양이와 같은 구역 · 보고 가능",
                    "Cat in this area · Report ready",
                ),
                AnimalJob::Dog => self.text(
                    "개와 같은 구역 · 보고 가능",
                    "Dog in this area · Report ready",
                ),
            }
            .into(),
            NativeMissionHint::Animal {
                job,
                progress,
                city_center,
                ..
            } => {
                let label = match job {
                    AnimalJob::Wolves | AnimalJob::Unknown => {
                        self.text("울창한 숲", "Dense forest")
                    }
                    AnimalJob::Cats => self.text("이셔우드 산장", "Isherwood cabin"),
                    AnimalJob::Dog => city_label(*city_center),
                };
                let mut goal = self.animal_goal(*job).to_owned();
                if let Some((slain, total)) = progress {
                    goal.push_str(&format!(" {slain}/{total}"));
                }
                let site = location(label);
                if site.width() + goal.width() <= width {
                    return format!("{site}{goal}");
                }
                // Keep the counter intact in the 52-cell journal row. Drop
                // a space first, then the terrain name for long addresses.
                let compact = format!("{} {goal}", site.trim_end());
                if compact.width() <= width {
                    compact
                } else {
                    format!("{} {goal}", location("").trim())
                }
            }
            NativeMissionHint::Recruited => self
                .text(
                    "추적자 합류 · 보고 가능",
                    "Tracker recruited · Report ready",
                )
                .into(),
            NativeMissionHint::Slain => self
                .text(
                    "호드 우두머리 처치 · 보고 가능",
                    "Horde master killed · Report ready",
                )
                .into(),
            NativeMissionHint::Horde {
                name, slain, total, ..
            } => named_hunt(self.text("숲", "Forest"), name, *slain, *total),
            NativeMissionHint::MotherSlain => self
                .text(
                    "어머니를 안식에 들게 함 · 보고 가능",
                    "Mother laid to rest · Report ready",
                )
                .into(),
            NativeMissionHint::Mother {
                name,
                slain,
                total,
                city_center,
                ..
            } => named_hunt(
                city_label(*city_center),
                name.unwrap_or(self.text("좀비가 된 어머니", "zombie mother")),
                *slain,
                *total,
            ),
            NativeMissionHint::Tracker { name, badge, .. } => {
                let mut action = if *badge {
                    self.text("배지 의뢰 수락", "Accept badge job")
                } else {
                    self.text("추적자 영입", "Recruit tracker")
                }
                .to_owned();
                if let Some(name) = name {
                    let label = match *name {
                        "tracker_gunslinger" => self.text("추적자", "Tracker"),
                        name => name,
                    };
                    action.push_str(&format!(" · {label}"));
                }
                let site = location(self.text("오두막", "Cabin"));
                format!("{site}{action}")
            }
        }
    }

    fn native_goal(self, data: &Catalog, objective: &NativeObjective<'_>) -> String {
        use NativeObjective::*;
        match objective {
            Ready => self.text("보고 가능", "Report ready").into(),
            Travel { terrain: Some(id) } => format!(
                "{} {}",
                self.text("방문", "Visit"),
                self.named(data, crt_core::Named::OvermapTerrain, id)
            ),
            Travel { terrain: None } => self
                .text("의뢰 목적지로 이동", "Reach the mission area")
                .into(),
            File(file) => format!("{} {file}", self.text("USB 파일 회수", "Recover USB file")),
            Hunt { slain, total } => format!(
                "{} {slain}/{total}",
                self.text("지정 표적 처치", "Designated kills")
            ),
            Animal => self
                .text("지정 동물 찾기", "Find the assigned animal")
                .into(),
            Person { action, name } => {
                let task = match action {
                    PersonGoal::Talk => self.text("대화", "Talk to"),
                    PersonGoal::Recruit => self.text("영입", "Recruit"),
                    PersonGoal::Eliminate => self.text("처치", "Eliminate"),
                };
                format!("{task} {name}")
            }
            Power => self
                .text("E 외부 전원 차단", "E disable external power")
                .into(),
            Repeater => self
                .text("E 중계기 모듈 설치", "E install repeater mod")
                .into(),
        }
    }

    /// The two opening objectives can be in different regions. Resolve the
    /// actual site before describing its direction from the player's region.
    fn opening_status(self, game: &Mission, id: &str, goal: &Goal) -> &'static str {
        let target = match goal {
            Goal::Visit(id) => id,
            Goal::Assignment(job) => &job.map,
            _ => return self.text("소지품에 추가", "Pick up"),
        };
        if game.scenario_world() {
            return self.scenario_bearing(game, id);
        }
        let Some(at) = game.campaign.as_ref().and_then(|c| {
            c.field_route
                .iter()
                .find_map(|(&pos, site)| (site.id == *target).then_some(pos))
        }) else {
            // Legacy campaigns without an explicit route used the eastern exit.
            return self.text("동쪽", "East");
        };
        self.region_bearing(game.region_coord(), at)
    }

    /// Resolve a campaign mission's direction from the player's current region
    /// and floor rather than always printing East (#349).
    fn mission_bearing(
        self,
        game: &Mission,
        def: &crt_core::community::MissionDefinition,
        delivery: Option<(&str, i8)>,
    ) -> &'static str {
        let Some(campaign) = game.campaign.as_ref() else {
            return self.text("동쪽", "East");
        };
        let found = delivery
            .and_then(|(map, z)| {
                campaign
                    .field_route
                    .iter()
                    .find_map(|(&coord, site)| (site.id == map).then_some((coord, z)))
            })
            .or_else(|| {
                let target = def.encounter_map().filter(|_| def.underground_issuer());
                if let Some(target) = target {
                    return campaign.field_route.iter().find_map(|(&coord, site)| {
                        site.elevations().find_map(|z| {
                            site.sections(z)?
                                .iter()
                                .any(|s| s.map == target)
                                .then_some((coord, z))
                        })
                    });
                }
                campaign.field_route.iter().find_map(|(&coord, site)| {
                    if def.route_maps().contains(&site.id) {
                        return Some((coord, 0));
                    }
                    site.elevations().find_map(|z| {
                        site.sections(z)?
                            .iter()
                            .any(|s| def.route_maps().contains(&s.map))
                            .then_some((coord, z))
                    })
                })
            });
        let Some((coord, z)) = found else {
            return self.text("동쪽", "East");
        };
        let here = game.region_coord();
        if coord != here {
            return self.region_bearing(here, coord);
        }
        match z.cmp(&game.world.elevation()) {
            std::cmp::Ordering::Less => self.text("아래층", "Below"),
            std::cmp::Ordering::Greater => self.text("위층", "Above"),
            std::cmp::Ordering::Equal => self.text("현재 구역", "Here"),
        }
    }

    fn scenario_bearing(self, game: &Mission, id: &str) -> &'static str {
        let Some([_, _, z]) = game.world.scenario_marker(id) else {
            return self.text("위치 미상", "Unknown location");
        };
        if let Some(direction) = game.world.scenario_bearing(id) {
            return self.compass_name(direction);
        }
        match z.cmp(&i32::from(game.world.elevation())) {
            std::cmp::Ordering::Less => self.text("아래층", "Below"),
            std::cmp::Ordering::Greater => self.text("위층", "Above"),
            std::cmp::Ordering::Equal => self.text("현재 구역", "Here"),
        }
    }

    fn region_bearing(
        self,
        from: crt_core::overmap::RegionCoord,
        to: crt_core::overmap::RegionCoord,
    ) -> &'static str {
        use crt_core::Direction::*;
        use std::cmp::Ordering::{Equal, Greater, Less};
        self.compass_name(match (to.x.cmp(&from.x), to.y.cmp(&from.y)) {
            (Equal, Equal) => return self.text("현재 구역", "Here"),
            (Equal, Less) => North,
            (Greater, Less) => NorthEast,
            (Greater, Equal) => East,
            (Greater, Greater) => SouthEast,
            (Equal, Greater) => South,
            (Less, Greater) => SouthWest,
            (Less, Equal) => West,
            (Less, Less) => NorthWest,
        })
    }

    pub(super) fn compass_name(self, direction: crt_core::Direction) -> &'static str {
        use crt_core::Direction::*;
        match direction {
            North => self.text("북쪽", "North"),
            NorthEast => self.text("북동쪽", "Northeast"),
            East => self.text("동쪽", "East"),
            SouthEast => self.text("남동쪽", "Southeast"),
            South => self.text("남쪽", "South"),
            SouthWest => self.text("남서쪽", "Southwest"),
            West => self.text("서쪽", "West"),
            NorthWest => self.text("북서쪽", "Northwest"),
        }
    }

    /// Scenario hunts have no NPC issuer. Use the mission title and named
    /// destination in both the creator and the active mission list.
    pub(super) fn opening_goal(
        self,
        data: &Catalog,
        mission: &crt_core::community::MissionDefinition,
    ) -> String {
        if let Goal::Assignment(job) = &mission.goal {
            let title = self.dialogue_text(&mission.name);
            let destination = self.named(data, crt_core::Named::OvermapTerrain, &job.map);
            return format!("{title} · {destination}");
        }
        self.mission_goal(data, &mission.goal, 0, 0)
    }

    /// The person of a mission by the id of a template or of a class.
    fn template_name<'a>(self, data: &'a Catalog, id: &'a str) -> &'a str {
        let people = data.community_catalog().ok();
        match people.and_then(|people| people.templates().get(id)) {
            // The rules put the id in the place of a missing name.
            Some(person) if person.name != id => self.occupation(&person.name),
            Some(person) => self.named(data, crt_core::Named::NpcClass, &person.class),
            None => self.named(data, crt_core::Named::NpcClass, id),
        }
    }

    pub(super) fn mission_goal(
        self,
        data: &Catalog,
        goal: &Goal,
        kills: u32,
        required: u32,
    ) -> String {
        match goal {
            Goal::Item { item, count } => {
                format!("{} ×{count}", self.item_name_by_id(data, item))
            }
            Goal::ItemGroup {
                group,
                count,
                choices,
            } => {
                let label = choices
                    .first()
                    .map(|id| self.item_name_by_id(data, id))
                    .unwrap_or(group.as_str());
                format!("{} {label} ×{count}", self.text("한 종류", "One type"))
            }
            Goal::Days(days) => format!(
                "{} {days}",
                self.text("대격변 후 경과 일수", "Days since cataclysm")
            ),
            Goal::NativeReport => self.text("BN 목표 보고", "Report BN objective").into(),
            Goal::Visit(map) => {
                let site = self.named(data, crt_core::Named::OvermapTerrain, map);
                if self.korean() {
                    format!("{site} 방문")
                } else {
                    format!("Visit {site}")
                }
            }
            Goal::Person {
                action,
                template,
                map,
                ..
            } => {
                let task = match action {
                    PersonGoal::Talk => self.text("대화", "Talk to"),
                    PersonGoal::Recruit => self.text("영입", "Recruit"),
                    PersonGoal::Eliminate => self.text("처치", "Eliminate"),
                };
                let site = self.named(data, crt_core::Named::OvermapTerrain, map);
                let who = self.template_name(data, template);
                format!("{task} {who} @ {site}")
            }
            Goal::Skill { skill, level } => format!("{} {level}", self.skill(skill)),
            Goal::KillType(id) => {
                format!("{} {kills}/{required}", self.monster_name_by_id(data, id))
            }
            Goal::KillSpecies(id) => {
                let label = self.named(data, crt_core::Named::Species, id);
                format!("{label} {kills}/{required}")
            }
            Goal::All(goals) | Goal::Any(goals) => {
                let op = if matches!(goal, Goal::All(_)) {
                    " + "
                } else {
                    " / "
                };
                // One goal of BN also takes an item that is not in the data.
                let known = |goal: &&Goal| match goal {
                    Goal::Item { item, .. } => data.item_definition(item).is_some(),
                    _ => true,
                };
                goals
                    .iter()
                    .filter(known)
                    .map(|g| self.mission_goal(data, g, kills, required))
                    .collect::<Vec<_>>()
                    .join(op)
            }
            Goal::Assignment(a) => {
                let text = match &a.action {
                    Objective::Hunt { monster, all, .. } => {
                        let task = if *all {
                            self.text("전부 처치", "Kill all")
                        } else {
                            self.text("처치", "Kill")
                        };
                        // A group of monsters has an id, but no name.
                        let prey = match data.monster_definition(monster) {
                            Some(def) => self.monster_name(def),
                            None => self.text("괴물", "monsters"),
                        };
                        format!("{task} {prey}")
                    }
                    Objective::Rescue { monster, .. } => format!(
                        "{} {}",
                        self.text("E 구조", "E rescue"),
                        self.monster_name_by_id(data, monster)
                    ),
                    Objective::Terminal { .. } => self.text("E 단말 조작", "E computer").into(),
                    Objective::Dialogue { required, .. } => {
                        format!("{} ×{required}", self.text("I 대화", "I talk"))
                    }
                    Objective::Safety => self.text("안전지대", "Reach safety").into(),
                    Objective::Eliminate { template } => {
                        let who = self.template_name(data, template);
                        format!("{} {who}", self.text("처치", "Eliminate"))
                    }
                };
                let site = self.named(data, crt_core::Named::OvermapTerrain, &a.map);
                format!("{text} @ {site}")
            }
            Goal::Unsupported => self
                .text("지원하지 않는 목표", "Unsupported objective")
                .into(),
        }
    }
}

/// Wrap one localized dialogue paragraph into lines fitting `max_width` display
/// columns (matching `controls/community.rs::wrap` at `<= 52` columns).
fn wrap_dialogue(text: &str, max_width: usize, out: &mut Vec<String>) {
    use unicode_width::UnicodeWidthChar;
    let limit = max_width.clamp(1, 52);
    for raw_line in text.lines() {
        let mut line = String::new();
        for word in raw_line.split_whitespace() {
            if !line.is_empty() {
                if line.width() + 1 + word.width() > limit {
                    out.push(std::mem::take(&mut line));
                } else {
                    line.push(' ');
                }
            }
            for ch in word.chars().filter(|ch| !ch.is_control()) {
                if line.width() + ch.width().unwrap_or(0) > limit {
                    out.push(std::mem::take(&mut line));
                }
                line.push(ch);
            }
        }
        if !line.is_empty() {
            out.push(line);
        }
    }
}

fn localized_dialogue(
    lang: Language,
    menu: &CommunityMenu,
    game: &Mission,
    npc: &Npc,
    width: usize,
) -> Vec<String> {
    let mut rows = Vec::new();
    for paragraph in menu.dialogue_paragraphs(game, npc) {
        let translated = lang.speech(&game.world, &paragraph);
        wrap_dialogue(&translated, width, &mut rows);
    }
    rows
}

/// Write `words` behind `title` on as many lines as they need, but on `limit`
/// at most. The last line then ends with the number of words that are missing.
fn wrap(title: &str, words: &[String], width: usize, limit: usize) -> Vec<String> {
    let mut lines = vec![title.to_owned()];
    for (i, word) in words.iter().enumerate() {
        let last = lines.len() >= limit;
        let row = lines.last_mut().expect("the title");
        let left = words.len() - i;
        let more = if last && left > 1 {
            format!(" +{}", left - 1).width()
        } else {
            0
        };
        if row.width() + 1 + word.width() + more <= width {
            row.push_str(&format!(" {word}"));
        } else if last {
            row.push_str(&format!(" +{left}"));
            break;
        } else {
            lines.push(format!("  {word}"));
        }
    }
    lines
}

impl View {
    /// The keys of the work that `npc` can take up now, and the one that ends it.
    fn labor_orders(&self, world: &World, npc: &Npc) -> Vec<String> {
        let kinds = [
            ('5', LaborKind::Sort),
            ('6', LaborKind::Till),
            ('7', LaborKind::ChopTrees),
            ('#', LaborKind::ChopPlanks),
            ('8', LaborKind::Fish),
            ('$', LaborKind::Mine),
            ('%', LaborKind::Butcher),
            ('&', LaborKind::Dissect),
            ('^', LaborKind::Build),
        ];
        let mut orders: Vec<_> = kinds
            .into_iter()
            .filter(|&(_, kind)| world.labor_ready(npc.id, kind))
            .map(|(key, kind)| format!("{key} {} ", self.language.labor(kind)))
            .collect();
        if world.resident_labor(npc.id).is_some() {
            let stop = self.language.text("작업 중지", "Stop work");
            orders.push(format!("9 {stop} "));
        }
        orders
    }

    /// The carried items that a sale list leaves out, with the reason. A stock
    /// is a count without room for a label or for some contents, such as a
    /// liquid. The two reasons share `limit` lines.
    fn unsold(
        &self,
        menu: &CommunityMenu,
        world: &World,
        npc: u32,
        width: usize,
        limit: usize,
    ) -> Vec<String> {
        if menu.input != CommunityInput::Sell {
            return Vec::new();
        }
        let refused = |test: &dyn Fn(u64) -> bool| -> Vec<_> {
            world
                .instances()
                .filter(|it| it.position.is_none() && !it.equipped && test(it.id))
                .map(|it| format!("#{}", it.id))
                .collect()
        };
        let tr = |ko, en| self.language.text(ko, en);
        let mut lines = Vec::new();
        for (title, items) in [
            (
                tr("내용물이 있어 못 팖:", "Not sold, has contents:"),
                refused(&|id| world.npc_refuses_contents(npc, id)),
            ),
            (
                tr("고유 정보가 있어 못 팖:", "Not sold, own label or data:"),
                refused(&|id| world.npc_refuses_state(npc, id)),
            ),
        ] {
            if !items.is_empty() {
                let left = limit.saturating_sub(lines.len()).max(1);
                lines.extend(wrap(title, &items, width, left));
            }
        }
        lines
    }
}

/// The worst hurt body part of a resident and how many others are hurt.
fn hurt_note(lang: Language, parts: &Parts) -> Option<(u8, String)> {
    let hurt: Vec<_> = parts.iter().filter(|(_, p)| p.hp < p.max).collect();
    // The lowest share of health comes first, the first part of a tie.
    let (part, pool) = *hurt.iter().min_by(|(_, a), (_, b)| {
        (u32::from(a.hp) * u32::from(b.max)).cmp(&(u32::from(b.hp) * u32::from(a.max)))
    })?;
    let mut note = format!(
        "{} {} {}/{}",
        lang.text("부상", "Hurt"),
        lang.body_part(part),
        pool.hp,
        pool.max
    );
    if pool.broken {
        note.push_str(lang.text(" 부러짐", " broken"));
    }
    if hurt.len() > 1 {
        note.push_str(&format!(" +{}", hurt.len() - 1));
    }
    Some((if pool.broken { DANGER } else { AMBER }, note))
}

/// A body part of a BN effect. `None` for the whole body.
fn part_name(lang: Language, part: &str) -> Option<&'static str> {
    Some(match part {
        "mouth" => lang.text("입", "Mouth"),
        "hand_l" => lang.text("왼손", "L hand"),
        "hand_r" => lang.text("오른손", "R hand"),
        "foot_l" => lang.text("왼발", "L foot"),
        "foot_r" => lang.text("오른발", "R foot"),
        id => lang.body_part(BodyPart::from_id(id)?),
    })
}

/// Every effect that BN shows: up to two as far as they fit, then the number of
/// the others. Rated ones come first. Level and body part follow the name as in
/// BN `effect::disp_name`. The names are BN text, which is not translated.
fn effects_note(lang: Language, effects: &[ResidentEffect<'_>], width: usize) -> Option<String> {
    let mut shown: Vec<_> = effects.iter().filter(|e| e.name.is_some()).collect();
    shown.sort_by_key(|e| !e.rated);
    let named: Vec<_> = shown
        .iter()
        .filter_map(|e| {
            let raw = e.name?;
            let mut name = super::effects::data_name(lang, raw);
            if e.single_name && e.level > 1 {
                name.push_str(&format!(" [{}]", e.level));
            }
            if let Some(part) = part_name(lang, e.part) {
                name.push_str(&format!(" ({part})"));
            }
            Some(name)
        })
        .collect();
    if named.is_empty() {
        return None;
    }
    let label = lang.text("효과", "Effects");
    let others = |count: usize| match named.len() - count {
        0 => String::new(),
        left => format!(", +{left}"),
    };
    let note = |count: usize| format!("{label} {}{}", named[..count].join(", "), others(count));
    if named.len() > 1 && note(2).width() <= width {
        return Some(note(2));
    }
    // A long name is cut, so that the number of the others stays.
    let rest = others(1);
    let space = width.saturating_sub(label.width() + 1 + rest.width());
    let first = fit_name(&named[0], space);
    Some(format!("{label} {first}{rest}"))
}

impl View {
    pub(super) fn visible_npc(&self, game: &Mission, p: Point, visible: bool) -> Option<bool> {
        if !visible || p == game.world.player() {
            return None;
        }
        game.world.npc_at(p).map(|npc| npc.hostile)
    }

    /// Everything that ails a resident at the moment, then the traits. Short
    /// notes share a row, and no note hides another one.
    fn resident_state(&self, world: &World, npc: &Npc, width: usize) -> Vec<String> {
        let lang = self.language;
        let tr = |ko, en| lang.text(ko, en);
        let mut notes = Vec::new();
        if let Some(rest) = world.companion_rest(npc.id) {
            match rest {
                crt_core::community::RestView::Asleep => {
                    notes.push((PALE, tr("잠듦", "Asleep").into()));
                }
                crt_core::community::RestView::Lying => {
                    notes.push((PALE, tr("눕는 중", "Lying down").into()));
                }
                crt_core::community::RestView::Seeking(_) => {
                    notes.push((PALE, tr("이동 중", "On the way").into()));
                }
            }
        } else if let Some(place) = world.companion_place(npc.id) {
            if npc.duty == Duty::Follow && npc.position != place {
                notes.push((PALE, tr("이동 중", "On the way").into()));
            }
        }
        if npc.webbed > 0 {
            let note = format!(
                "{} ×{}   {} -{}",
                tr("거미줄에 덮임", "Webbed"),
                npc.webbed,
                tr("속도", "Speed"),
                npc.web_speed_penalty()
            );
            notes.push((DANGER, note));
        }
        for (kind, left) in world.resident_conditions(npc.id) {
            let note = format!("{} {}s", lang.combat_condition(kind), seconds(left));
            notes.push((AMBER, note));
        }
        notes.extend(world.resident_mood(npc.id).map(|mood| match mood {
            ResidentMood::Fleeing(left) => (
                DANGER,
                format!("{} {left}{}", tr("도망침", "Fleeing"), tr("초", "s")),
            ),
            ResidentMood::AvoidingFire => (AMBER, tr("불을 피하는 중", "Avoiding fire").into()),
            ResidentMood::Fighting => (AMBER, tr("교전 중", "Fighting").into()),
        }));
        if world.resident_aiming_at_player(npc.id) {
            notes.push((DANGER, tr("나를 조준 중", "Aiming at you").into()));
        }
        if let Some((rounds, capacity)) = world.resident_loaded_rounds(npc.id) {
            notes.push((
                PALE,
                format!("{} {rounds}/{capacity}", tr("장전", "Loaded")),
            ));
        }
        if world.resident_out_of_ammo(npc.id) {
            notes.push((AMBER, tr("탄약 없음", "Out of ammo").into()));
        }
        let parts = npc.profile().and_then(|p| p.parts.as_ref());
        notes.extend(parts.and_then(|p| hurt_note(lang, p)));
        let effects = effects_note(lang, &world.resident_effects(npc.id), width);
        notes.extend(effects.map(|note| (PALE, note)));
        let changes = world.mission_rewards();
        if let Some(status) = changes.and_then(|r| r.residents.get(&npc.id)) {
            if status.infection {
                notes.push((
                    DANGER,
                    tr("감염   속도 -80", "Infection   Speed -80").into(),
                ));
            }
            let now = world.elapsed_moves();
            if status.revival_until.is_some_and(|at| at > now) {
                let note = tr("발효종 회복 중", "Sourdough starter recovering");
                notes.push((AMBER, note.into()));
            }
        }
        let traits = world.shown_resident_traits(npc.id);
        if !traits.is_empty() {
            let note = format!("{} {}", tr("특성", "Traits"), traits.join(", "));
            notes.push((PALE, note));
        }
        let mut rows: Vec<String> = Vec::new();
        let mut used = 0;
        for (tint, note) in notes {
            let note = fit_name(&note, width);
            let size = note.width();
            let note = self.paint(tint, note);
            match rows.last_mut() {
                Some(row) if used + 3 + size <= width => {
                    row.push_str(&format!("   {note}"));
                    used += 3 + size;
                }
                _ => {
                    rows.push(format!("  {note}"));
                    used = size;
                }
            }
        }
        rows
    }

    pub(super) fn community_feedback(
        &self,
        game: &Mission,
        place: impl Into<Place>,
    ) -> Option<String> {
        let place = place.into();
        let width = place.width();
        let lang = self.language;
        if let Some(report) = game.cat_report() {
            use crt_core::community::CatOutcome;
            let outcome = match report.outcome {
                CatOutcome::Captured => lang.text("고양이 포획 성공", "Cat captured"),
                CatOutcome::Escaped => lang.text("고양이가 달아났습니다", "Cat escaped"),
                CatOutcome::Released => lang.text("고양이 방생 완료", "Cat released"),
                CatOutcome::Blocked => {
                    lang.text("방생할 칸이 막혔습니다", "Release square blocked")
                }
            };
            return Some(fit_name(
                &format!(
                    "{outcome} · {} #{} · {} {}",
                    lang.text("닭장", "Cage"),
                    report.cage,
                    report.moves,
                    lang.text("이동력", "moves"),
                ),
                width,
            ));
        }
        let report = game.community_report()?;
        let npc = game.world.npc(report.id)?;
        if let Some(claim) = &report.claim {
            let outcome = if claim.success {
                lang.text("허위 보고 성공", "Lie believed")
            } else {
                lang.text("허위 보고 발각", "Lie exposed")
            };
            let mut line = format!(
                "{outcome}  {}%  {} +{}",
                claim.chance,
                lang.text("화술 연습", "Speech practice"),
                claim.practice,
            );
            if npc.hostile {
                line.push_str(lang.text("  적대적", "  Hostile"));
            } else if !game.phase.finished() && CommunityMenu::default().can_read_reply(game, npc) {
                let first = CommunityMenu::neighbors(&game.world)
                    .next()
                    .is_some_and(|n| n.id == npc.id);
                line.push_str(place.keys(if first {
                    lang.text("  \" L 응답", "  \" L reply")
                } else {
                    lang.text("  \" [ ] L 응답", "  \" [ ] L reply")
                }));
            }
            return Some(fit_name(&line, width));
        }
        let pet = report
            .completed
            .as_deref()
            .filter(|_| game.world.mission_rewards().is_some())
            .and_then(|id| game.world.mission_definition(id)?.mission_pet_name());
        let followup = report.completed.as_ref().and_then(|id| {
            npc.quests().position(|q| {
                q.status == QuestStatus::Offered
                    && q.followup_of.is_some_and(|uid| {
                        npc.quests().any(|p| {
                            p.native_uid == Some(uid)
                                && p.id == *id
                                && p.status == QuestStatus::Completed
                        })
                    })
            })
        });
        let detail = if report.input == CommunityInput::AskTraining {
            let request = game.world.training_accounts()?.get(&npc.id)?.last_request?;
            if request.success {
                lang.text("수업을 허락했습니다.", "Lesson approved.")
            } else if request.route == TrainingRoute::Foodperson {
                lang.training_block(TrainingBlock::Refused)
            } else {
                lang.training_block(TrainingBlock::Cooldown)
            }
            .to_owned()
        } else if matches!(
            report.input,
            CommunityInput::Train | CommunityInput::PrivateLesson
        ) {
            let lesson = game.world.mission_lessons()?.get(&npc.id)?;
            let data = game.world.map().catalog();
            let subject = if lesson.is_spell() {
                lang.spell_name(data, lesson.subject_id())
            } else if lesson.is_style() {
                lang.style_name(data, lesson.subject_id())
            } else {
                lang.skill(lesson.subject_id())
            };
            if lesson.finished_at.is_some() {
                if lesson.learned_new_spell() {
                    format!("{} {subject}", lang.text("주문 습득", "Learned spell"))
                } else if lesson.is_style() {
                    format!("{} {subject}", lang.text("무술 습득", "Learned"))
                } else {
                    format!("{subject} +{} XP", lesson.xp)
                }
            } else {
                let hint = lang.text("  다시 대화 후 Z", "  Talk again, press Z");
                format!("{subject}{}", place.keys(hint))
            }
        } else if let Some(index) = followup {
            let label = lang.text("후속 의뢰", "Follow-up");
            format!("{label} {}{}", index + 1, place.keys("  [N]"))
        } else if let Some(name) = pet {
            if game.world.last_mission_pet_awarded(report.id) {
                format!("{} {name}", lang.text("동물 동료", "Animal companion"))
            } else {
                lang.text("동물을 놓을 공간 없음", "No room for the animal")
                    .into()
            }
        } else if let Some(recipe) = report.learned.first() {
            let data = game.world.map().catalog();
            let name = lang.item_name_by_id(data, recipe);
            format!("{} {name}", lang.text("학습", "Learned"))
        } else if report.input.negotiation() {
            if report.received == 1 {
                lang.text("장비를 받았습니다.", "Instrument received.")
                    .into()
            } else {
                lang.text("거절했습니다.", "Request declined.").into()
            }
        } else if report.input.trade() {
            format!("{} {}¢", lang.text("잔액", "Credit"), npc.balance())
        } else if report.received > 0 {
            format!("{} {}", lang.text("수령", "Received"), report.received)
        } else if !report.message.is_empty() {
            let said = game.world.mission_speech(&report.message);
            lang.speech(&game.world, &said)
        } else {
            lang.resident_name(&game.world, &npc.name).to_owned()
        };
        Some(fit_name(
            &format!(
                "{}   {}s   {detail}",
                lang.topic(report.input),
                seconds(report.moves)
            ),
            width,
        ))
    }

    fn training_request(
        &self,
        world: &World,
        npc: &Npc,
        offer: TrainingOffer,
        line: impl Fn(&str) -> String,
    ) -> Vec<String> {
        let lang = self.language;
        let tr = |ko, en| lang.text(ko, en);
        let mut lines = Vec::new();
        if let Some(reason) = offer.blocked {
            lines.push(self.paint(DANGER, line(lang.training_block(reason))));
            if reason == TrainingBlock::Cooldown {
                if let Some(account) = world.training_accounts().and_then(|m| m.get(&npc.id)) {
                    let left = account.blocked_until.saturating_sub(world.elapsed_moves());
                    lines.push(line(&format!(
                        "{} {}s",
                        tr("다시 요청하기까지", "Next request in"),
                        seconds(left)
                    )));
                }
            }
            lines.push(line(tr("I 대화   . 닫기", "I talk   . close")));
        } else if let Some(chance) = offer.chance {
            lines.push(self.paint(
                AMBER,
                line(&format!(
                    "{} {chance}%",
                    tr("설득 성공률", "Persuasion chance")
                )),
            ));
            lines.push(line(if offer.free {
                tr("동료에게 무료로 배웁니다.", "Allies teach for free.")
            } else {
                tr(
                    "허락을 받은 뒤 수업료를 확인하세요.",
                    "Review tuition before you enroll.",
                )
            }));
            lines.push(line(if offer.route == TrainingRoute::Foodperson {
                tr(
                    "실패하면 다시 요청할 수 없습니다.",
                    "If you fail, you cannot ask again.",
                )
            } else {
                tr(
                    "실패하면 한 시간 뒤에 다시 요청하세요.",
                    "If you fail, try again in one hour.",
                )
            }));
            lines.push(line(tr(
                ". 설득 시도   Y 기술 목록   I 대화",
                ". Persuade   Y skill list   I talk",
            )));
        }
        lines
    }

    pub(super) fn community_panel(&self, session: &Session, cols: u16, rows: u16) -> Vec<String> {
        use CommunityInput::*;
        let menu = &session.community;
        if let Some(tab) = menu.journal {
            return self.mission_journal(session, tab, cols, rows);
        }
        let world = &session.mission.world;
        let lang = self.language;
        let tr = |ko, en| lang.text(ko, en);
        let width = usize::from(cols.saturating_sub(4));
        let line = |s: &str| format!("  {}", fit_name(s, width));
        let rule = self.paint(DIM, line(&"─".repeat(width.min(72))));
        let count = CommunityMenu::neighbors(world).count();
        let title = self.paint(
            RUST,
            line(&format!(
                "{}   {}   {}",
                tr("생존자", "SURVIVORS"),
                lang.topic(menu.input),
                tr("일시 정지", "PAUSED")
            )),
        );
        let close = line(tr(
            "\" / Esc 닫기   P 저장   R 재시작   Q 종료",
            "\" / Esc back   P save   R restart   Q quit",
        ));
        #[cfg(feature = "lua")]
        if let Some(question) = menu.lua.as_ref().and_then(|s| s.question.as_deref()) {
            return vec![
                title,
                rule,
                line(question),
                line(tr("Y 허용   N 취소", "Y allow   N cancel")),
                close,
            ];
        }
        if let Some(npc) = menu.selected(world) {
            if let Some([what, ask, keys]) = self.accost_question(menu, world, npc) {
                return vec![
                    title,
                    self.paint(MINT, line(&what)),
                    rule,
                    self.paint(DANGER, line(&ask)),
                    line(&keys),
                    close,
                ];
            }
        }
        if let Some(npc) = menu.selected(world).filter(|_| menu.confirm) {
            if let Some((class, locked)) = menu.lockout(world, npc) {
                let mut lines = vec![
                    title,
                    self.paint(MINT, line(lang.resident_name(world, &npc.name))),
                    rule,
                ];
                let question = [
                    tr(
                        "이 주문을 배우면 다음 클래스가 됩니다:",
                        "Learning this spell makes you this class:",
                    )
                    .to_owned(),
                    class.to_owned(),
                    tr(
                        "그리고 다음은 영원히 얻을 수 없습니다:",
                        "It also locks you out of:",
                    )
                    .to_owned(),
                ];
                lines.extend(question.iter().map(|s| line(s)));
                let names: Vec<_> = locked.iter().map(|&s| s.to_owned()).collect();
                let space = usize::from(rows).saturating_sub(12).max(1);
                lines.extend(
                    wrap("", &names, width, space)
                        .iter()
                        .map(|s| self.paint(AMBER, line(s))),
                );
                lines.push(line(tr("계속할까요?", "Continue?")));
                lines.push(line(tr(
                    "Y 배우기   N 취소 (비용 없음)",
                    "Y learn   N cancel (no cost)",
                )));
                lines.push(close);
                return lines;
            }
        }
        if let Some(npc) = menu.selected(world).filter(|_| menu.drafting(world)) {
            return self.draft_panel(session, npc, cols, rows);
        }
        if !menu.field && matches!(menu.input, Talk | Dave(_)) {
            if let Some((npc, scene)) = menu
                .selected(world)
                .and_then(|npc| Some((npc, world.dave_dialogue(npc.id)?)))
            {
                let mut lines = vec![
                    title,
                    self.paint(MINT, line(lang.resident_name(world, &npc.name))),
                    rule,
                ];
                let dialogue = localized_dialogue(lang, menu, &session.mission, npc, width);
                let space = usize::from(rows).saturating_sub(8 + scene.replies.len());
                lines.extend(
                    dialogue
                        .iter()
                        .skip(menu.index)
                        .take(space)
                        .map(|s| line(s)),
                );
                for (choice, _) in scene.replies {
                    let input = Dave(choice);
                    let cursor = if input == menu.input { ">" } else { " " };
                    lines.push(line(&format!(
                        "{cursor} {}  {}",
                        input.key(),
                        lang.topic(input)
                    )));
                }
                lines.push(line(tr(
                    "숫자 선택   . 확정   J/K 스크롤   M 의뢰",
                    "Number to select   . confirm   J/K scroll   M job",
                )));
                lines.push(close);
                return lines;
            }
        }
        if let Some((id, at, total)) = world.field_target() {
            if menu.field || menu.selected(world).is_none() {
                if let Some((uid, target, release)) =
                    session.mission.cat_action_in(menu.cat_direction)
                {
                    let label = if release {
                        tr("고양이를 놓을 칸", "Release square")
                    } else {
                        tr("지정 고양이", "Marked cat")
                    };
                    let hint = if release && world.native_cat_capture_enabled() {
                        tr(
                            "의뢰인 구역에 놓아야 보고할 수 있습니다.",
                            "Release in the giver's area to report the rescue.",
                        )
                    } else if release {
                        tr(
                            "고양이를 놓은 뒤 의뢰인에게 보고하세요.",
                            "Release the cat, then report to the giver.",
                        )
                    } else {
                        tr(
                            "닭장을 들고 의뢰인 구역으로 돌아가세요.",
                            "Carry the cage back to the giver's area.",
                        )
                    };
                    let mut lines = vec![
                        title,
                        rule,
                        line(&format!("{} #{uid}", tr("고양이 구조 의뢰", "Cat rescue"))),
                        line(&format!("{label} ({},{})", target.x, target.y)),
                        line(hint),
                    ];
                    if world.native_cat_capture_enabled() {
                        if let Some(odds) = world.native_cat_chance(menu.cat_direction) {
                            lines.push(line(&format!(
                                "{} 1/{odds} · {}",
                                tr("포획 확률", "Chance"),
                                tr("성공 0 · 실패 100 이동력", "Success 0 · Escape 100 moves")
                            )));
                        } else {
                            lines.push(line(tr(
                                "방생 0 이동력 · 막힌 칸이면 닭장에 남음",
                                "Release 0 moves · Blocked? Cat stays in cage.",
                            )));
                        }
                        lines.push(line(if menu.field {
                            tr(
                                "방향키 / 숫자패드 선택   E 기본 칸",
                                "Arrows / numpad to choose   E default square",
                            )
                        } else {
                            tr(
                                "E 누른 뒤 방향키 / 숫자패드로 칸 선택",
                                "Press E, then choose with arrows or numpad",
                            )
                        }));
                    }
                    lines.push(line(&format!(
                        "{} {}",
                        if menu.field { "." } else { "E ." },
                        lang.field_action(&session.mission)
                    )));
                    lines.push(close);
                    return lines;
                }
                if id == "MISSION_GET_ZOMBIE_BLOOD_ANAL" {
                    let mut lines = vec![title, rule, line(tr("병원 의뢰", "Hospital assignment"))];
                    if world.can_collect_sample() {
                        lines.push(line(tr("E 키트 사용   . 확정", "E use kit   . confirm")));
                    } else if let Some((console, machine)) = world.hospital_console() {
                        lines.push(line(&format!(
                            "{} ({},{})   {} ({},{})",
                            tr("단말기", "Console"),
                            console.x,
                            console.y,
                            tr("장비", "Machine"),
                            machine.x,
                            machine.y
                        )));
                        let message = match world.hospital_progress() {
                            Some(p) if p.download.is_some() => tr(
                                "기록된 USB를 의사에게 전달하세요.",
                                "Bring the recorded USB drive to the doctor.",
                            ),
                            Some(_) => tr(
                                "임무 아이템과 빈 USB가 필요합니다.",
                                "Requires the mission item and a blank USB drive.",
                            ),
                            None => tr(
                                "좀비 시체 칸에서 키트를 사용하세요.",
                                "Use the kit on a zombie corpse tile.",
                            ),
                        };
                        lines.push(line(message));
                        lines.push(line(tr("E 단말기   . 확정", "E terminal   . confirm")));
                    }
                    lines.push(close);
                    return lines;
                }
                if let Some(status) = world.convoy_status().filter(|s| s.on_site) {
                    let body = status.corpse.map_or_else(
                        || tr("찾을 수 없음", "not on the ground").to_owned(),
                        |p| format!("({},{})", p.x, p.y),
                    );
                    let name = status
                        .cards
                        .get(menu.index)
                        .map_or_else(|| tr("없음", "none").to_owned(), |id| format!("#{id}"));
                    let hint = if status.reported {
                        tr(
                            "기록과 장비를 제출했습니다.",
                            "The recording and kit have been returned.",
                        )
                    } else if !status.active {
                        tr("활성 의뢰 없음", "No active assignment.")
                    } else if status.ready {
                        tr(
                            "기록한 카드와 키트를 반납하세요.",
                            "Return the recorded card and kit.",
                        )
                    } else if status.download.is_some() {
                        tr(
                            "기록을 담은 카드를 다시 챙기세요.",
                            "Retrieve the card with the recording.",
                        )
                    } else if world.is_riding() {
                        tr("먼저 내리세요.", "Dismount first.")
                    } else if status.corpse != Some(world.player()) {
                        tr(
                            "시신이 있는 칸에 서세요.",
                            "Stand on the casualty's square.",
                        )
                    } else if !status.kit_carried || status.cards.is_empty() {
                        tr(
                            "지급한 키트와 데이터 카드가 필요합니다.",
                            "Carry the issued kit and a data card.",
                        )
                    } else if status.card.is_some()
                        && status.card != status.cards.get(menu.index).copied()
                    {
                        tr(
                            "다른 카드로 처음부터 기록합니다.",
                            "Using another card restarts the scan.",
                        )
                    } else {
                        tr(
                            "한 번에 최대 10분 동안 기록합니다.",
                            "Record for up to ten minutes per action.",
                        )
                    };
                    let remaining = if status.card.is_some()
                        && status.card != status.cards.get(menu.index).copied()
                        && status.download.is_none()
                    {
                        status.moves
                    } else {
                        status.remaining
                    };
                    return vec![
                        title,
                        rule,
                        line(tr("호송대 기억 복사", "Convoy memory scan")),
                        line(&format!(
                            "{} {}   {} #{}",
                            tr("시신", "Body"),
                            body,
                            tr("키트", "Kit"),
                            status.kit
                        )),
                        line(&format!(
                            "{} {}  J/K {}",
                            tr("데이터 카드", "Data card"),
                            name,
                            tr("선택", "select")
                        )),
                        line(&format!(
                            "{} {} {} / {}",
                            tr("남은 시간", "Remaining"),
                            remaining.div_ceil(6000),
                            tr("분", "min"),
                            status.moves.div_ceil(6000)
                        )),
                        line(hint),
                        line(tr("E 현장   . 확인", "E scene   . confirm")),
                        close,
                    ];
                }
                if let Some(panel) = world.analyzer() {
                    use crt_core::community::AnalyzerResult;
                    let pad = panel.scanner;
                    let message = match panel.last {
                        Some(AnalyzerResult::Printed) => tr(
                            "발밑에 기록을 출력했습니다.",
                            "Transcript printed at your feet.",
                        ),
                        Some(AnalyzerResult::DataError) => tr(
                            "판독 오류. 블랙박스는 온전합니다.",
                            "Read error. The black box is intact.",
                        ),
                        Some(AnalyzerResult::Manhacks(_)) => {
                            tr("경비 로봇이 작동했습니다.", "Security robots activated.")
                        }
                        Some(AnalyzerResult::Shock(_)) => tr(
                            "단말기에서 전기 충격이 발생했습니다.",
                            "Console discharged an electric shock.",
                        ),
                        None => tr(
                            "단말기 옆에서 분석하세요.",
                            "Stand beside the console to scan.",
                        ),
                    };
                    let status = if let Some(until) = panel.blocked_until {
                        format!(
                            "{} {}s",
                            tr("잠금 해제까지", "Locked for"),
                            seconds(until.saturating_sub(world.elapsed_moves()))
                        )
                    } else {
                        format!(
                            "{} {}/2",
                            tr("인증 단계", "Security checks"),
                            panel.unlocked
                        )
                    };
                    return vec![
                        title,
                        rule,
                        line("Mk IV Algorithmic Data Analyzer"),
                        line(&format!(
                            "{} ({},{})   {} ({},{})",
                            tr("단말기", "Console"),
                            at.x,
                            at.y,
                            tr("파란 칸", "Blue pad"),
                            pad.x,
                            pad.y
                        )),
                        line(tr(
                            "파란 칸에 블랙박스 하나만 놓으세요.",
                            "Drop only the black box on the blue pad.",
                        )),
                        line(&status),
                        line(message),
                        line(tr("E 분석   . 확정", "E analyze   . confirm")),
                        close,
                    ];
                }
                let info = world.field_site_info();
                let heading = world
                    .mission_definition(id)
                    .map(|def| lang.dialogue_text(&def.name))
                    .unwrap_or_else(|| id.to_owned());
                let mut lines = vec![title, rule, line(&heading)];
                match info.and_then(|i| i.hunt) {
                    Some((remaining, hunt_total, true)) => {
                        lines.push(line(&format!(
                            "{} ({},{}) · {}",
                            tr("장소", "Location"),
                            at.x,
                            at.y,
                            tr("보고 가능", "Ready to report")
                        )));
                        if remaining > 0 {
                            lines.push(line(&format!(
                                "{} {remaining}/{hunt_total}",
                                tr("남은 표적", "Targets left")
                            )));
                        }
                        lines.push(line(tr(
                            "의뢰인에게 돌아가 보고하세요.",
                            "Return to the giver to report.",
                        )));
                    }
                    Some((remaining, hunt_total, false)) => {
                        lines.push(line(&format!(
                            "{} ({},{}) · {remaining}/{hunt_total}",
                            tr("장소", "Location"),
                            at.x,
                            at.y
                        )));
                        lines.push(line(tr(
                            "지정된 표적을 처치하세요.",
                            "Defeat the marked target.",
                        )));
                    }
                    None => {
                        lines.push(line(&format!(
                            "{} ({},{}) ×{total}",
                            tr("장소", "Location"),
                            at.x,
                            at.y
                        )));
                        if info.map_or(true, |i| i.actionable) {
                            lines.push(line(tr(
                                "E 현장 행동   . 확정",
                                "E field action   . confirm",
                            )));
                            lines.push(line(tr(
                                "단말, 구조 대상 또는 비적대 표적에 접근하세요.",
                                "Approach the terminal, animal or peaceful target.",
                            )));
                        }
                    }
                }
                lines.push(close);
                return lines;
            }
        }
        let refuge = world.refuge_mission().map(|q| {
            let status = match q.completed_at {
                Some(_) => tr("완료", "Complete"),
                None if session.mission.scenario_world() => {
                    lang.scenario_bearing(&session.mission, crt_core::community::REFUGEE_MISSION)
                }
                None => tr("동쪽", "East"),
            };
            self.paint(
                AMBER,
                line(&format!(
                    "{}   {status}",
                    tr("피난민 센터", "Refugee center")
                )),
            )
        });
        let scenario = world.opening_missions().filter_map(|q| {
            let def = world.mission_definition(&q.id)?;
            let status = if q.completed_at.is_some() {
                tr("완료", "Complete")
            } else {
                lang.opening_status(&session.mission, &def.id, &def.goal)
            };
            Some(self.paint(
                AMBER,
                line(&format!(
                    "{}   {status}   {}",
                    tr("시작 임무", "Starting mission"),
                    lang.opening_goal(world.map().catalog(), def)
                )),
            ))
        });
        let scenario: Vec<_> = scenario.chain(refuge).collect();
        let Some(npc) = menu.selected(world) else {
            if !scenario.is_empty() {
                let mut shown = vec![title, rule];
                shown.extend(scenario);
                shown.push(close);
                return shown;
            }
            return vec![
                title,
                rule,
                line(tr(
                    "우호적인 생존자(N) 옆으로 이동하세요.",
                    "Stand next to a friendly survivor (N).",
                )),
                close,
            ];
        };
        let controls = self.paint(
            AMBER,
            line(if menu.only_greets(world, npc) {
                tr(
                    "J/K 이동   [ ] 사람 변경",
                    "J/K scroll   [ ] switch survivor",
                )
            } else {
                tr(
                    "J/K 이동   [ ] 사람 변경   . 실행",
                    "J/K scroll   [ ] switch survivor   . confirm",
                )
            }),
        );
        if !world.npc_in_reach(npc) {
            let mut lines = vec![
                title,
                rule,
                line(&format!(
                    "[ ] {}/{}   {}",
                    menu.npc + 1,
                    count,
                    lang.resident_name(world, &npc.name)
                )),
                line(tr(". 의뢰 메시지 전달", ". Deliver the mission message")),
            ];
            lines.extend(
                localized_dialogue(lang, menu, &session.mission, npc, width)
                    .iter()
                    .skip(menu.index)
                    .take(usize::from(rows.saturating_sub(9)))
                    .map(|text| line(text)),
            );
            lines.extend([controls, close]);
            return lines;
        }
        let exposed = world.mission_claim_exposed(npc.id, menu.quest_index);
        let claim = menu.claim_chance(&session.mission, npc);
        if menu.input == ClaimVictory {
            let Some((chance, penalty)) = claim.zip(world.mission_claim_penalty()) else {
                return vec![
                    title,
                    rule,
                    line(tr("보고할 수 없습니다.", "Cannot report this kill.")),
                    close,
                ];
            };
            let dialogue = localized_dialogue(lang, menu, &session.mission, npc, width);
            let mut risk = format!(
                "{}  {} {:+}  {} {:+}  {} {:+}",
                tr("발각 시", "If caught"),
                tr("신뢰", "Trust"),
                penalty.trust,
                tr("평가", "Value"),
                penalty.value,
                tr("분노", "Anger"),
                penalty.anger,
            );
            if penalty.fear != 0 {
                risk.push_str(&format!("  {} {:+}", tr("두려움", "Fear"), penalty.fear));
            }
            let mut lines = vec![
                title,
                self.paint(MINT, line(lang.resident_name(world, &npc.name))),
                rule,
                self.paint(
                    AMBER,
                    line(tr(
                        "목표를 처치했다고 거짓으로 보고할까요?",
                        "Lie about killing the target?",
                    )),
                ),
                line(&format!(
                    "{} {chance}%",
                    tr("성공 확률", "Chance of success")
                )),
                self.paint(DANGER, line(&risk)),
                line(tr(
                    "발각되면 의뢰가 종료됩니다.",
                    "If caught, you lose this assignment.",
                )),
            ];
            lines.extend(
                dialogue
                    .iter()
                    .skip(menu.index)
                    .take(usize::from(rows.saturating_sub(13)))
                    .map(|text| line(text)),
            );
            lines.push(line(&format!(
                "J/K {}/{}   {}",
                menu.index + 1,
                dialogue.len().max(1),
                tr(
                    "Enter / . 허위 보고   M 취소",
                    "Enter / . tell the lie   M cancel"
                )
            )));
            lines.push(close);
            return lines;
        }
        if menu.input == AskTraining {
            let Some(offer) = menu.private_offer(world, npc) else {
                return vec![
                    title,
                    rule,
                    line(tr("수업을 요청할 수 없습니다.", "No lesson available.")),
                    close,
                ];
            };
            let mut lines = vec![
                title,
                self.paint(MINT, line(lang.resident_name(world, &npc.name))),
                rule,
            ];
            lines.extend(self.training_request(world, npc, offer, line));
            lines.push(close);
            return lines;
        }
        let spell_work = |left: u32, expert: u8| {
            line(&format!(
                "{} {left}   {} ×{expert}",
                tr("남은 작업", "Work left"),
                tr("배수", "Multiplier"),
            ))
        };
        if menu.input == Train {
            if let Some(lesson) = world.pending_lesson(npc.id) {
                let data = world.map().catalog();
                let subject_label = if lesson.is_spell() {
                    lang.spell_name(data, lesson.subject_id())
                } else if lesson.is_style() {
                    lang.style_name(data, lesson.subject_id())
                } else {
                    lang.skill(lesson.subject_id())
                };
                let mut lines = vec![
                    title,
                    self.paint(MINT, line(lang.resident_name(world, &npc.name))),
                    rule,
                    line(&format!(
                        "{}  {subject_label}",
                        if lesson.mission.is_none()
                            && !world
                                .training_accounts()
                                .and_then(|a| a.get(&npc.id))
                                .is_some_and(|a| a.lessons > 0)
                        {
                            tr("BN 수업 계속", "Resume BN lesson")
                        } else {
                            tr("수업 계속", "Resume lesson")
                        },
                    )),
                    line(&format!(
                        "{} {}/{}",
                        tr("진행", "Work"),
                        lesson.worked,
                        lesson.required
                    )),
                    line(&format!(
                        "{} {}s",
                        tr("남은 시간", "Time left"),
                        seconds(u64::from(world.lesson_duration(lesson)))
                    )),
                ];
                if let Some(expert) = lesson.spell_expert() {
                    lines.push(spell_work(lesson.remaining(), expert));
                    lines.push(line(&format!(
                        "{}   {} {}¢",
                        tr("수업료 무료", "Tuition free"),
                        tr("거래 신용", "Credit"),
                        npc.balance()
                    )));
                    if let Some(class) = CommunityMenu::pending_class(world, npc) {
                        let class_label = lang.mutation_name(data, class);
                        lines.push(line(&format!(
                            "{} {class_label}",
                            tr("클래스 획득", "Gain class")
                        )));
                    }
                }
                lines.push(line(if lesson.is_spell() {
                    tr(
                        ". 최대 300초 주문 학습   I 대화",
                        ". Study spell up to 300s   I talk",
                    )
                } else if lesson.is_style() {
                    tr(". 최대 60초 수련   I 대화", ". Train up to 60s   I talk")
                } else {
                    tr(". 최대 30초 학습   I 대화", ". Study up to 30s   I talk")
                }));
                lines.push(close);
                return lines;
            }
        }
        if menu.input.lists_lessons() {
            let list = menu.lessons(world, npc);
            let mut lines = vec![
                title,
                self.paint(MINT, line(lang.resident_name(world, &npc.name))),
                line(if !list.spells.is_empty() {
                    tr(
                        "    나   교사   주문·무술·기술",
                        "   You  Tutor   Spells, styles and skills",
                    )
                } else if list.styles.is_empty() {
                    tr("    나   교사   기술", "   You  Tutor   Skill")
                } else {
                    tr(
                        "    나   교사   무술과 기술",
                        "   You  Tutor   Styles and skills",
                    )
                }),
                rule,
            ];
            let training = menu.input == Train;
            let private = menu.private_offer(world, npc);
            let extra = if training || menu.input == PrivateLesson {
                2
            } else {
                0
            };
            let spell = list.spells.get(menu.index);
            let page =
                usize::from(rows.saturating_sub(10 + extra + u16::from(!list.spells.is_empty())))
                    .max(1);
            let first = menu.index / page * page;
            if list.len() == 0 {
                lines.push(line(tr(
                    "배울 수 있는 기술이 없습니다.",
                    "No skills above your level.",
                )));
            }
            let data = world.map().catalog();
            for index in (first..list.len()).take(page) {
                let (marker, color) = if index == menu.index {
                    ('>', AMBER)
                } else {
                    (' ', WATER)
                };
                let row = if let Some(s) = list.spells.get(index) {
                    let level = s
                        .student
                        .map_or_else(|| tr("신규", "New").to_owned(), |n| n.to_string());
                    let spell_label = lang.spell_name(data, s.id);
                    format!(
                        "{marker} {} {level} / {}  ×{}  {spell_label}",
                        tr("주문", "Spell"),
                        s.teacher,
                        s.expert,
                    )
                } else if let Some(style) = list.style(index) {
                    let style_label = lang.style_name(data, style.id);
                    format!("{marker} {}   {style_label}", tr("무술 30분", "Style 30m"))
                } else {
                    let skill = list.skill(index).expect("listed skill");
                    let skill_label = lang.skill(skill.id);
                    format!(
                        "{marker} {:>4}  {:>5}   {skill_label}",
                        skill.student, skill.teacher
                    )
                };
                lines.push(self.paint(color, line(&row)));
            }
            if let Some(s) = spell {
                let minutes = s.required.div_ceil(60 * crt_core::MOVES_PER_TURN);
                let subject = if let Some(class) = CommunityMenu::new_spell_class(world, s) {
                    format!(
                        "{} {}",
                        tr("클래스 획득", "Gain class"),
                        lang.mutation_name(data, class)
                    )
                } else {
                    format!(
                        "{} {}   {}",
                        tr("난이도", "Difficulty"),
                        s.difficulty,
                        lang.skill(s.skill)
                    )
                };
                let paused = world
                    .pending_lesson(npc.id)
                    .filter(|l| menu.input == PrivateLesson && l.paused && l.subject_id() == s.id);
                lines.push(line(&format!(
                    "{} {minutes}{}   {subject}",
                    if paused.is_some() {
                        tr("전체", "Total")
                    } else {
                        tr("공부하기", "Study")
                    },
                    tr("분", "m")
                )));
                if let Some(lesson) = paused {
                    lines.push(spell_work(lesson.remaining(), s.expert));
                }
            }
            let hint = if menu.input == PrivateLesson {
                let paused = world.pending_lesson(npc.id).filter(|l| l.paused);
                if let Some(lesson) = paused {
                    lines.push(line(&format!(
                        "{} {}/{}  {}s",
                        tr("중단한 수업", "Paused lesson"),
                        lesson.worked,
                        lesson.required,
                        seconds(u64::from(world.lesson_duration(lesson)))
                    )));
                    lines.push(line(tr(
                        "Z로 비용 없이 계속할 수 있습니다.",
                        "Z continues without a new fee.",
                    )));
                }
                let fee = private.and_then(|o| list.price(menu.index, o));
                let amount = match fee {
                    Some(0) => tr("수업료 무료", "Tuition free").to_owned(),
                    Some(cost) => format!("{} {cost}¢", tr("수업료", "Tuition")),
                    None => tr("수강 불가", "Unavailable").to_owned(),
                };
                lines.push(self.paint(
                    AMBER,
                    line(&format!(
                        "{amount}   {} {}¢",
                        tr("거래 신용", "Credit"),
                        npc.balance()
                    )),
                ));
                if fee.is_some_and(|n| n > npc.credit) {
                    // With goods the same action can pay and begin.
                    let barter = crate::controls::deals(world);
                    let text = if barter {
                        tr(
                            "신용이 부족합니다. S로 물품을 내고 배우세요.",
                            "Not enough credit. S pays with goods.",
                        )
                    } else {
                        tr(
                            "신용이 부족합니다. S로 물품을 판매하세요.",
                            "Not enough credit. Press S to sell items.",
                        )
                    };
                    lines.push(self.paint(DANGER, line(text)));
                    if barter {
                        tr("S 물품   Y 목록", "S goods   Y list")
                    } else {
                        tr("S 판매   Y 목록", "S sell   Y list")
                    }
                } else {
                    let text = if list.skill(menu.index).is_some_and(|r| r.student >= 10) {
                        tr("이미 최고 레벨입니다.", "Already at the skill limit.")
                    } else if menu.blocked || fee.is_none() {
                        tr("지금은 수강할 수 없습니다.", "Cannot enroll right now.")
                    } else if spell.is_some() {
                        tr(
                            "최대 300초 주문 학습 후 Z로 계속하세요.",
                            "Study spell up to 300s. Resume with Z.",
                        )
                    } else if list.style(menu.index).is_some() {
                        tr(
                            "최대 60초 수련합니다. Z로 계속하세요.",
                            "Train up to 60s. Resume with Z.",
                        )
                    } else {
                        tr(
                            "최대 30초 학습합니다. Z로 계속하세요.",
                            "Study up to 30s. Resume with Z.",
                        )
                    };
                    lines.push(line(text));
                    if paused.is_some() {
                        tr(". 재신청   Z 무료 계속", ". Re-enroll   Z resume free")
                    } else {
                        tr(". 수강 신청   Y 목록", ". Enroll   Y list")
                    }
                }
            } else if training {
                if let Some(job) = world.npc_quest_at(npc.id, menu.quest_index) {
                    let amount = match world.mission_trade_credit_at(npc.id, menu.quest_index) {
                        Some(credit) => format!("{} {credit}¢", tr("대체할 신용", "Instead of")),
                        None => tr("거래 신용 없음", "No trade credit").to_owned(),
                    };
                    let job_name = lang.dialogue_text(&job.name);
                    lines.push(self.paint(AMBER, line(&format!("{amount}   {job_name}"))));
                }
                let text = if menu.blocked {
                    tr("의뢰 조건을 확인하세요.", "Check the mission requirements.")
                } else if spell.is_some() {
                    tr(
                        "보고 후 최대 300초 주문을 학습합니다.",
                        "Report, then study the spell for up to 300s.",
                    )
                } else if list.style(menu.index).is_some() {
                    tr(
                        "보고 후 최대 60초 수련합니다.",
                        "Report, then train for up to 60s.",
                    )
                } else if list.skill(menu.index).is_some_and(|r| r.student >= 10) {
                    tr("이미 최고 레벨입니다.", "Already at the skill limit.")
                } else {
                    tr(
                        "보고 후 최대 30초 학습합니다.",
                        "Report, then study for up to 30s.",
                    )
                };
                lines.push(line(text));
                tr(". 보고하고 배우기   Y 목록", ". Report and train   Y list")
            } else if menu.can_train(world, npc) {
                if private.is_some() {
                    tr(
                        "Z 보상 교습   W 개인 수업   . 닫기",
                        "Z reward lesson   W private   . close",
                    )
                } else {
                    tr("Z 보상 교습   . 닫기", "Z reward lesson   . close")
                }
            } else if private.is_some() {
                tr("W 개인 수업   . 닫기", "W private lesson   . close")
            } else {
                tr("I 대화   M 의뢰   . 닫기", "I talk   M mission   . close")
            };
            lines.push(line(&format!(
                "J/K {}/{}   {hint}",
                if list.len() == 0 { 0 } else { menu.index + 1 },
                list.len(),
            )));
            lines.push(close);
            return lines;
        }
        if let Some(speech) = menu
            .speech(&session.mission, npc)
            .filter(|_| menu.reading())
        {
            use crt_core::community::MissionTopic;
            let stage = match speech.topic {
                MissionTopic::Rejected => tr("제안 거절", "Offer declined"),
                MissionTopic::Accepted => tr("의뢰 수락", "Mission accepted"),
                MissionTopic::Success => tr("보고 완료", "Mission reported"),
                MissionTopic::Failure => tr("의뢰 실패", "Mission failed"),
                MissionTopic::SuccessLie => tr("허위 보고 발각", "Lie exposed"),
                _ => unreachable!("only replies can be read here"),
            };
            let mut lines = vec![
                title,
                self.paint(
                    MINT,
                    line(&format!(
                        "{stage}   {}",
                        lang.resident_name(world, &npc.name)
                    )),
                ),
                rule,
            ];
            let dialogue = localized_dialogue(lang, menu, &session.mission, npc, width);
            let shown_offset = menu.index.min(dialogue.len().saturating_sub(1));
            lines.extend(
                dialogue
                    .iter()
                    .skip(shown_offset)
                    .take(usize::from(rows.saturating_sub(11)))
                    .map(|text| line(text)),
            );
            if let Some(next) = speech.next.and_then(|id| world.mission_definition(id)) {
                let next_name = lang.dialogue_text(&next.name);
                lines.push(self.paint(
                    AMBER,
                    line(&format!(
                        "{}   {next_name}",
                        tr("M 후속 의뢰", "M next mission"),
                    )),
                ));
            }
            lines.push(line(&format!(
                "J/K {}/{}   {}",
                menu.index + 1,
                dialogue.len().max(1),
                if menu.can_cycle_claim_reply(&session.mission, npc) {
                    tr(
                        "M 의뢰   N 다음 의뢰   . 닫기",
                        "M job   N next mission   . close",
                    )
                } else {
                    tr("M 의뢰   . 닫기", "M mission   . close")
                }
            )));
            lines.push(close);
            return lines;
        }
        let rep = world.reputation(&npc.faction).expect("known faction");
        let mut state = self.resident_state(world, npc, width);
        if world.companion_rest(npc.id) == Some(crt_core::community::RestView::Asleep) {
            state.push(self.paint(
                AMBER,
                tr(
                    "자고 있다. 따라오라고 하거나 지키게 하면 깬다.",
                    "Asleep. Follow or Guard wakes them.",
                ),
            ));
        }
        let work = self.labor_orders(world, npc);
        if !work.is_empty() {
            state.extend(wrap("", &work, width, 2).iter().map(|s| line(s.trim())));
        }
        if let Some(hint) = self.accost_hint(menu, world, npc, width) {
            state.push(self.paint(DIM, hint));
        }
        if state.is_empty() {
            state.push(rule.clone());
        }
        let old_body = world.left_body() == Some(npc.id);
        let shown_name =
            crate::controls::community::control::shown_name(world, npc.id, &npc.name, lang);
        let mut lines = vec![
            title,
            self.paint(
                MINT,
                line(&format!(
                    "[ ] {}/{}   {}   HP {}/{}   {}",
                    menu.npc + 1,
                    count,
                    world
                        .resident_labor(npc.id)
                        .map_or_else(|| lang.duty(npc.duty), |kind| lang.labor(kind)),
                    npc.hp,
                    npc.max_hp(),
                    shown_name
                )),
            ),
            line(&format!(
                "{} {}¢   {} {:+}   {} {:+}",
                tr("잔액", "Credit"),
                npc.balance(),
                tr("호감", "Likes"),
                rep.likes,
                tr("존중", "Respect"),
                rep.respect
            )),
            line(&if old_body {
                format!(
                    "{}   {},{}",
                    tr("원래 몸", "Your old body"),
                    npc.position.x,
                    npc.position.y
                )
            } else {
                format!(
                    "{}   {},{}",
                    lang.faction_name(world, &npc.faction),
                    npc.position.x,
                    npc.position.y
                )
            }),
        ];
        let mut reserved = 14 + state.len() as u16;
        lines.extend(state);
        if let Some(gear) = &npc.gear {
            let arm = gear
                .weapon
                .and_then(|id| world.cargo_item(id))
                .map_or(tr("비무장", "Unarmed"), |item| {
                    lang.item_name_of(world, item.kind)
                });
            lines.push(line(&format!(
                "{} {arm}   {} {}   {} {}",
                tr("무기", "Weapon"),
                tr("착용", "Worn"),
                gear.worn.len(),
                tr("소지", "Carried"),
                gear.carried.len()
            )));
            reserved += 1;
        }
        if let Some(offer) = world
            .negotiation(npc.id)
            .filter(|_| menu.input == Talk || menu.input.negotiation())
        {
            let mc = lang.item_name_by_id(world.map().catalog(), "microcentrifuge");
            lines.push(line(&format!(
                "{mc}    B {} {}¢",
                tr("구매", "Buy"),
                offer.price
            )));
            lines.push(line(&format!(
                "+ {} {}%   H {} {}%",
                tr("설득", "Persuade"),
                offer.persuade,
                tr("위협", "Intimidate"),
                offer.intimidate
            )));
            reserved += 2;
        }
        reserved += u16::try_from(scenario.len()).unwrap_or_default();
        lines.extend(scenario);
        if let Some(c) = npc.native_contact.as_ref().filter(|_| menu.input == Talk) {
            lines.push(line(&format!(
                "BN {} {:+}  {} {:+}  {} {:+}  {} {:+}",
                tr("신뢰", "Trust"),
                c.trust,
                tr("두려움", "Fear"),
                c.fear,
                tr("평가", "Value"),
                c.value,
                tr("분노", "Anger"),
                c.anger
            )));
            lines.push(line(&format!(
                "{}{} {}  {} {}  {} {}",
                if c.follower {
                    tr("동료  ", "Ally  ")
                } else {
                    ""
                },
                tr("기존 완료", "BN done"),
                c.completed,
                tr("실패", "Failed"),
                c.failed,
                tr("기록 전용", "Read-only"),
                c.unavailable
            )));
            reserved += 2;
        }
        if let Some(o) = world
            .mission_opinions()
            .and_then(|opinions| opinions.get(&npc.id))
            .filter(|_| menu.input == Talk)
        {
            lines.push(line(&format!(
                "{} {} {:+}  {} {:+}  {} {}",
                tr("임무", "Jobs"),
                tr("평가", "Value"),
                o.value,
                tr("분노", "Anger"),
                o.anger,
                tr("세력 힘", "Power"),
                rep.power.unwrap_or_default(),
            )));
            reserved += 1;
            if o.trust != 0 || o.fear != 0 {
                lines.push(line(&format!(
                    "{} {:+}  {} {:+}",
                    tr("신뢰", "Trust"),
                    o.trust,
                    tr("두려움", "Fear"),
                    o.fear
                )));
                reserved += 1;
            }
        }
        if let Some(o) = world
            .volunteer_opinions()
            .and_then(|opinions| opinions.get(&npc.id))
            .filter(|_| menu.input == Talk)
        {
            lines.push(line(&format!(
                "{} {} {:+}  {} {:+}  {} {:+}  {} {:+}",
                tr("무보수", "Unpaid"),
                tr("신뢰", "Trust"),
                o.trust,
                tr("두려움", "Fear"),
                o.fear,
                tr("평가", "Value"),
                o.value,
                tr("분노", "Anger"),
                o.anger,
            )));
            reserved += 1;
        }
        // Leave three rows for the goods themselves.
        let limit = usize::from(rows.saturating_sub(reserved + 3)).max(1);
        for text in self.unsold(menu, world, npc.id, width, limit) {
            lines.push(self.paint(DIM, line(&text)));
            reserved += 1;
        }
        if let Some(left) = world.restock_in(npc.id).filter(|_| menu.input == Buy) {
            lines.push(self.paint(DIM, line(&self.language.next_delivery(left))));
            reserved += 1;
        }
        let space = usize::from(rows.saturating_sub(reserved)).max(1);
        if menu.input.trade() {
            let goods = menu.goods(world, npc);
            let start = menu.index / space * space;
            if goods.is_empty() {
                lines.push(line(tr("거래할 물품이 없습니다.", "No eligible items.")));
            }
            for (i, row) in goods.iter().enumerate().skip(start).take(space) {
                let (marker, color) = if i == menu.index {
                    ('>', AMBER)
                } else {
                    (' ', WATER)
                };
                let id = row.physical.map_or(String::new(), |n| format!("#{n} "));
                let price = row.price.map_or(String::new(), |n| format!("{n}¢ "));
                // What a sale takes along with a container.
                let inside = (row.physical).map_or(String::new(), |n| {
                    format!(
                        "{}{}",
                        self.bottle_liquid_mark(world, n),
                        nested_mark(self.language, world, n)
                    )
                });
                let display = self.ware_name(world, row);
                lines.push(self.paint(
                    color,
                    line(&format!(
                        "{marker} {}   {price}{id}×{}  {}{inside}",
                        i + 1,
                        row.quantity,
                        match row.physical {
                            Some(id) => self.own_name(world, id, &display).to_string(),
                            None => display,
                        }
                    )),
                ));
            }
        } else {
            if matches!(
                menu.input,
                Mission | Accept | Complete | Volunteer | Abandon
            ) {
                if let Some((q, def)) = npc
                    .quests()
                    .nth(menu.quest_index)
                    .zip(world.npc_quest_at(npc.id, menu.quest_index))
                {
                    let selector = if let Some(uid) = q.followup_of.and(q.native_uid) {
                        format!(
                            "N {}/{}  {} #{uid}  ",
                            menu.quest_index + 1,
                            npc.quests().count(),
                            tr("후속 의뢰", "Follow-up")
                        )
                    } else if npc.other_quests.is_empty() {
                        String::new()
                    } else {
                        format!(
                            "{} {}/{}   ",
                            tr("N 다음", "N next"),
                            menu.quest_index + 1,
                            npc.quests().count()
                        )
                    };
                    let deadline = q.deadline.map_or(String::new(), |time| {
                        format!(
                            "   {}s",
                            seconds(time.saturating_sub(world.elapsed_moves()))
                        )
                    });
                    let amount = if menu.input == Volunteer {
                        format!("{} {}¢", tr("포기할 신용", "Waive"), def.value)
                    } else if let Some(credit) =
                        world.mission_trade_credit_at(npc.id, menu.quest_index)
                    {
                        format!("{credit}¢")
                    } else {
                        tr("거래 신용 없음", "No trade credit").to_owned()
                    };
                    lines.push(if exposed {
                        self.paint(
                            DANGER,
                            line(&format!(
                                "{selector}{}",
                                tr(
                                    "허위 보고 발각 · 의뢰 종료",
                                    "Lie exposed · Assignment closed"
                                )
                            )),
                        )
                    } else {
                        self.paint(
                            AMBER,
                            line(&format!(
                                "{selector}{}   {amount}{deadline}",
                                lang.quest_status(q.status)
                            )),
                        )
                    });
                    let native = q.native_uid.and_then(|uid| world.native_objective(uid));
                    let mut goal = if let Some(hint) = session.native_mission_hint(npc, q) {
                        lang.native_mission_goal(&hint, width)
                    } else if let Some(job) = session.native_animal_job(q) {
                        if q.status == QuestStatus::Offered
                            && !menu.missing_target(world, npc)
                            && session.mission.bn_world().is_some_and(|save| match job {
                                AnimalJob::Dog => save.includes_native_city(),
                                _ => save.includes_native_packs(),
                            })
                        {
                            lang.animal_offer(job).into()
                        } else {
                            lang.animal_goal(job).into()
                        }
                    } else if session.native_city_job(q) {
                        tr("좀비가 된 어머니 처치", "Kill the zombie mother").into()
                    } else if session.native_horde_job(q) {
                        tr("호드 우두머리 처치", "Kill the horde master").into()
                    } else if session.native_tracker_job(q) {
                        tr("추적자 영입", "Recruit tracker").into()
                    } else if let Some(target) = &native {
                        lang.native_goal(world.map().catalog(), target)
                    } else {
                        lang.mission_goal(world.map().catalog(), &def.goal, q.kills, def.kills)
                    };
                    let underground = session.mission.campaign.as_ref().and_then(|campaign| {
                        let target = def.encounter_map()?;
                        let name = match target {
                            "microlab_generic" => tr("마이크로랩", "Microlab"),
                            "microlab_portal_elevator_nether_glass" => {
                                tr("물리 연구소", "Physics lab")
                            }
                            "underground_lab_cargo_stationA_sub_station" => {
                                tr("물류센터", "Logistics")
                            }
                            "lab_security_z-5" => tr("보안동", "Security"),
                            "office_tower_collapse_b_a0" => tr("무너진 빌딩", "Collapsed tower"),
                            _ => return None,
                        };
                        let z = campaign.field_route.values().find_map(|site| {
                            site.elevations().find(|&z| {
                                z < 0
                                    && site
                                        .sections(z)
                                        .is_some_and(|rooms| rooms.iter().any(|s| s.map == target))
                            })
                        })?;
                        Some(format!("{name} B{}  ", -z))
                    });
                    if let Some(location) = &underground {
                        goal.insert_str(0, location);
                    }
                    let delivery = def
                        .mission_item_site()
                        .filter(|_| world.mission_rewards().is_some())
                        .map(|site| (site, 0))
                        .or_else(|| {
                            let campaign = session.mission.campaign.as_ref()?;
                            if underground.is_some()
                                || !matches!(def.goal, Goal::Item { .. })
                                || campaign.quest_giver.as_ref() != Some(&npc.template)
                                || campaign.rules < crate::mission::CampaignRules::MissionSites
                            {
                                return None;
                            }
                            campaign.field_route.values().find_map(|site| {
                                if def.route_maps().contains(&site.id) {
                                    return Some((site.id.as_str(), 0));
                                }
                                def.encounter_map()?;
                                site.elevations().find_map(|z| {
                                    site.sections(z)?
                                        .iter()
                                        .any(|section| def.route_maps().contains(&section.map))
                                        .then_some((site.id.as_str(), z))
                                })
                            })
                        });
                    if def.underground_issuer() {
                        if let Some(map) = def.encounter_map() {
                            goal.push_str(&format!(" @ {map} (z=-2)"));
                        }
                    } else if let Some((map, z)) = delivery {
                        if z != 0 {
                            goal.push_str(&format!(" @ Z{z:+} {map}"));
                        } else {
                            goal.push_str(&format!(" @ {map}"));
                        }
                    }
                    let prefix =
                        if native.is_none() && menu.quest_index == 0 && world.quest_ready(npc.id) {
                            tr("보고 가능  ", "Report ready  ").to_owned()
                        } else if (delivery.is_some()
                            || underground.is_some()
                            || matches!(
                                def.goal,
                                Goal::Visit(_) | Goal::Person { .. } | Goal::Assignment(_)
                            ))
                            && session.mission.campaign.as_ref().is_some_and(|c| {
                                // A resident met en route can send the survivor to
                                // another building, as Chris does from the cabin.
                                c.quest_site.is_some()
                                    && (c.quest_giver.as_ref() == Some(&npc.template)
                                        || matches!(&def.goal, Goal::Person {site: Some(id), ..}
                                            if c.field_route.values().any(|site| &site.id == id)))
                            })
                        {
                            format!(
                                "{}  ",
                                lang.mission_bearing(&session.mission, def, delivery)
                            )
                        } else {
                            String::new()
                        };
                    lines.push(line(&format!("{prefix}{goal}")));
                } else {
                    lines.push(line(tr("의뢰가 없습니다.", "No mission.")));
                }
            } else {
                lines.push(line(&format!(
                    "{} {} kcal   {} {}",
                    tr("보유 식량", "Food"),
                    npc.food_kcal,
                    tr("물", "Water"),
                    npc.water
                )));
                if let Some(camp) = world.camp() {
                    lines.push(line(&format!(
                        "{} {},{}   {} kcal   {} {}",
                        tr("야영지", "Camp"),
                        camp.position.x,
                        camp.position.y,
                        camp.food_kcal,
                        tr("물", "Water"),
                        camp.water
                    )));
                }
            }
            let dialogue = localized_dialogue(lang, menu, &session.mission, npc, width);
            let prompt = if menu.input == Talk && world.quest_contact(npc.id) {
                use crt_core::community::VaultTopic;
                Some(match world.vault_topic(npc.id) {
                    Some(VaultTopic::Marshal) => tr(
                        ". 연방 보안관 자격으로 출입 허가 요청",
                        ". Request clearance as a marshal",
                    ),
                    Some(VaultTopic::Military) => tr(
                        ". 군인 자격으로 출입 허가 요청",
                        ". Request military clearance",
                    ),
                    Some(VaultTopic::Report) => tr(
                        ". 대장의 상황 보고서 받기",
                        ". Collect the captain's report",
                    ),
                    Some(VaultTopic::Frequencies) => {
                        tr(". 통신 주파수 목록 받기", ". Collect the frequency list")
                    }
                    None if world.writ_contact(npc.id) => {
                        tr(". 교역 계약서 받기", ". Collect the trade agreement")
                    }
                    None if world.prospectus_contact(npc.id) => {
                        tr(". 목장 안내서 받기", ". Ask for the ranch prospectus")
                    }
                    None => tr(". 의뢰 메시지 전달", ". Deliver the mission message"),
                })
            } else if !world.expedition_offer(npc.id) {
                Some(if npc.template == "old_guard_necropolis_commo" {
                    tr(
                        "대장의 허가와 통신대 수색 의뢰가 필요합니다.",
                        "Get clearance and locate the comms team for the captain.",
                    )
                } else {
                    tr(
                        "보안관 배지를 착용하거나 연방 요원·군인 자격이 필요합니다.",
                        "Wear a marshal badge or present federal or military credentials.",
                    )
                })
            } else {
                None
            };
            let talk = || tr(". 대화하기", ". Talk");
            let prompt = prompt.or_else(|| menu.can_converse(&session.mission, npc).then(talk));
            if let Some(hint) = prompt {
                lines.push(line(hint));
            }
            let max_lines = space.saturating_sub(2 + usize::from(prompt.is_some()));
            let shown_slice: Vec<_> = dialogue.iter().skip(menu.index).take(max_lines).collect();
            for text in &shown_slice {
                lines.push(line(text));
            }
            if menu.index + shown_slice.len() < dialogue.len() {
                lines.push(self.paint(
                    DIM,
                    line(&format!(
                        "… ({}/{}, {})",
                        menu.index + shown_slice.len(),
                        dialogue.len(),
                        tr("J/K 스크롤", "J/K scroll")
                    )),
                ));
            }
        }
        if menu.blocked {
            lines.push(self.paint(
                DANGER,
                line(if menu.only_greets(world, npc) {
                    tr(
                        "이 말이 전부입니다. 의뢰·명령·거래를 고르세요.",
                        "That is all. Pick a job, order or trade.",
                    )
                } else {
                    tr("조건을 충족하지 못했습니다.", "Requirements are not met.")
                }),
            ));
        }
        let mut shortcuts = Vec::new();
        if menu.can_decline(&session.mission, npc) {
            shortcuts.push(tr("O 제안 거절", "O decline offer"));
        }
        if menu.can_read_reply(&session.mission, npc) {
            shortcuts.push(tr("L 직전 응답", "L last reply"));
        }
        if menu.can_browse_skills(world, npc) {
            shortcuts.push(tr("Y 기술", "Y skills"));
        }
        if menu.can_train(world, npc) {
            shortcuts.push(if world.pending_lesson(npc.id).is_some() {
                tr("Z 수업 계속", "Z resume")
            } else {
                tr("Z 보상 교습", "Z lesson")
            });
        }
        if let Some((_, _, release)) = session.mission.cat_action() {
            shortcuts.insert(
                0,
                if release {
                    tr("E 고양이 방생", "E release cat")
                } else {
                    tr("E 고양이 포획", "E cage cat")
                },
            );
        }
        let divider = if shortcuts.is_empty() {
            rule
        } else {
            self.paint(MINT, line(&shortcuts.join("   ")))
        };
        lines.push(divider);
        if old_body {
            lines.extend([
                line(tr(
                    "동료 명령에서 O로 돌아가기",
                    "Return via Companion orders (O)",
                )),
                controls,
                close,
            ]);
            return lines;
        }
        lines.extend([
            line(if menu.missing_target(world, npc) {
                tr(
                    "이 저장에 목표 지점이 없어 수락할 수 없습니다.",
                    "Target missing from this save. Cannot accept.",
                )
            } else if exposed {
                if npc.quests().count() > 1 {
                    tr(
                        "I 대화   M 의뢰 기록   N 다음 의뢰",
                        "I talk   M mission record   N next mission",
                    )
                } else {
                    tr("I 대화   M 의뢰 기록", "I talk   M mission record")
                }
            } else if claim.is_some() {
                tr(
                    "I 대화  M 의뢰  A 수락  C 완료  ! 허위 보고  X 포기",
                    "I talk  M job  A take  C finish  ! lie  X abandon",
                )
            } else {
                tr(
                    "I 대화   M 의뢰   A 수락   C 완료   X 포기",
                    "I talk   M job   A accept   C finish   X abandon",
                )
            }),
            line(
                match (
                    world.can_order_follow(npc.id),
                    menu.private_offer(world, npc).is_some(),
                ) {
                    (true, true) => tr(
                        "F 동행   G 경계   T 정착   V 채집   W 개인 수업",
                        "F follow  G guard  T settle  V forage  W lesson",
                    ),
                    (true, false) => tr(
                        "F 동행   G 경계   T 정착   V 채집",
                        "F follow   G guard   T settle   V forage",
                    ),
                    (false, true) => tr(
                        "G 경계   T 정착   V 채집   W 개인 수업",
                        "G guard   T settle   V forage   W lesson",
                    ),
                    (false, false) => {
                        tr("G 경계   T 정착   V 채집", "G guard   T settle   V forage")
                    }
                },
            ),
            line(&format!(
                "{}{}",
                if world.can_trade(npc.id) {
                    tr("B 구매   S 판매   ", "B buy   S sell   ")
                } else {
                    ""
                },
                if !exposed && world.can_decline_payment(npc.id, menu.quest_index) {
                    tr(
                        "D 식량 기부   U 무보수 완료",
                        "D donate food   U decline payment",
                    )
                } else {
                    tr("D 식량 기부", "D donate one serving")
                },
            )),
            controls,
            close,
        ]);
        lines
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Travel past a hunt on the way to the second target. The journal
    /// must send the survivor back west, including from a side road.
    #[test]
    fn opening_target_bearing_tracks_the_current_region() {
        use crt_core::overmap::RegionCoord;
        let hunt = RegionCoord::new(1, 0);
        for (x, y, ko, en) in [
            (0, 0, "동쪽", "East"),
            (1, 0, "현재 구역", "Here"),
            (2, 0, "서쪽", "West"),
            (2, 1, "북서쪽", "Northwest"),
            (i32::MIN, -1, "남동쪽", "Southeast"),
        ] {
            let from = RegionCoord::new(x, y);
            assert_eq!(Language::Ko.region_bearing(from, hunt), ko);
            assert_eq!(Language::En.region_bearing(from, hunt), en);
        }
    }

    /// The record of a mission names a kind of monsters, a person or a place
    /// by an id. Write the goal of every stock mission, and find no id in it:
    /// the names of the data have no underscore. One goal is read in full in
    /// a Korean browser without language files.
    #[test]
    fn a_goal_has_names_and_no_ids() {
        use crate::{client::tests::checkout, view::names::said_languages};
        let data = &checkout().0;
        let people = data.community_catalog().unwrap();
        let raw: Vec<_> = (people.missions().iter())
            .map(|(id, job)| (id, Language::En.mission_goal(data, &job.goal, 0, 1)))
            .filter(|(_, goal)| goal.contains('_'))
            .collect();
        assert!(raw.is_empty(), "{raw:#?}");
        let goal = Goal::KillSpecies("ZOMBIE".into());
        let read = said_languages().map(|language| language.mission_goal(data, &goal, 3, 100));
        assert_eq!(read, ["좀비 3/100", "zombie 3/100"]);
    }

    /// A trader can refuse hundreds of items. No line may be wider than the
    /// screen, and shown and missing words must add up for every limit.
    #[test]
    fn a_wrapped_list_counts_what_is_missing() {
        let words: Vec<_> = (1..=120).map(|n| format!("#{n}")).collect();
        for (limit, width) in [(1, 20), (2, 33), (3, 52), (100, 20)] {
            let lines = wrap("title:", &words, width, limit);
            assert!(lines.len() <= limit);
            assert!(lines.iter().all(|row| row.width() <= width), "{lines:?}");
            let text = lines.join(" ");
            let shown = text.split_whitespace().filter(|w| w.starts_with('#'));
            let missing = text.split_once('+').map_or(0, |(_, n)| n.parse().unwrap());
            assert_eq!(shown.count() + missing, words.len(), "{lines:?}");
            assert_eq!(missing == 0, limit == 100);
        }
        let two = &words[..2];
        assert_eq!(wrap("t:", two, 8, 1), ["t: #1 #2"]);
        assert_eq!(wrap("t:", two, 8, 2), ["t: #1 #2"]);
        assert_eq!(wrap("t:", two, 7, 2), ["t: #1", "  #2"]);
        assert_eq!(wrap("t:", two, 7, 1), ["t: +2"]);
    }

    /// The talk screen names the worst hurt part of a resident, in both
    /// languages and within a narrow screen. A whole resident gets no note.
    #[test]
    fn a_hurt_part_is_noted_with_the_number_of_the_others() {
        use crt_core::community::ResidentPart;
        let part = |hp, broken| ResidentPart {
            hp,
            max: 84,
            broken,
        };
        let parts = |arm, broken| {
            Parts::new([
                part(43, false),
                part(84, false),
                part(arm, broken),
                part(84, false),
                part(12, false),
                part(84, false),
            ])
        };
        for (lang, broken, plain) in [
            (
                Language::Ko,
                "부상 왼팔 0/84 부러짐 +2",
                "부상 왼다리 12/84 +1",
            ),
            (
                Language::En,
                "Hurt L arm 0/84 broken +2",
                "Hurt L leg 12/84 +1",
            ),
        ] {
            let note = hurt_note(lang, &parts(0, true)).unwrap();
            assert_eq!(note, (DANGER, broken.to_owned()));
            assert!(note.1.width() <= 54);
            let note = hurt_note(lang, &parts(84, false)).unwrap();
            assert_eq!(note, (AMBER, plain.to_owned()));
        }
        let whole = Parts::new([part(84, false); 6]);
        assert_eq!(hurt_note(Language::En, &whole), None);
    }

    fn effect<'a>(
        name: Option<&'a str>,
        level: u16,
        part: &'a str,
        single_name: bool,
        rated: bool,
    ) -> ResidentEffect<'a> {
        ResidentEffect {
            id: "x",
            part,
            seconds: None,
            level,
            name,
            single_name,
            rated,
        }
    }

    /// Every effect with a BN name appears or is counted: two by name, the rated
    /// ones first, then a count. A level is shown when one name serves all.
    #[test]
    fn effects_are_noted_by_name_and_level() {
        let effects = [
            effect(Some("Following"), 1, "num_bp", true, false),
            effect(Some("Bandaged"), 4, "num_bp", true, true),
            effect(None, 2, "num_bp", true, true),
            effect(Some("Deep Bite"), 2, "num_bp", false, true),
            effect(Some("Infected"), 1, "num_bp", true, true),
        ];
        for (lang, expected) in [
            (Language::Ko, "효과 Bandaged [4], Deep Bite, +2"),
            (Language::En, "Effects Bandaged [4], Deep Bite, +2"),
        ] {
            let note = effects_note(lang, &effects, 54).unwrap();
            assert_eq!(note, expected);
            assert!(note.width() <= 54);
        }
    }

    /// BN rates no frostbite and no drunkenness, and shows both on the screen of
    /// an NPC. So the note of CRT must name them too.
    #[test]
    fn an_effect_without_a_rating_is_noted() {
        let effects = [
            effect(Some("Frostbite"), 2, "num_bp", false, false),
            effect(Some("Trashed"), 3, "num_bp", false, false),
        ];
        assert_eq!(
            effects_note(Language::En, &effects, 54).unwrap(),
            "Effects Frostbite, Trashed"
        );
        assert_eq!(effects_note(Language::En, &[], 54), None);
    }

    /// The same effect on two limbs is told apart by the limb, as BN does. A
    /// narrow screen keeps the number of the effects that do not fit.
    #[test]
    fn an_effect_is_noted_with_its_body_part() {
        let effects = [
            effect(Some("Bleeding"), 1, "arm_l", false, true),
            effect(Some("Bleeding"), 1, "leg_r", false, true),
        ];
        for (lang, expected) in [
            (Language::Ko, "효과 Bleeding (왼팔), Bleeding (오른다리)"),
            (Language::En, "Effects Bleeding (L arm), Bleeding (R leg)"),
        ] {
            let note = effects_note(lang, &effects, 54).unwrap();
            assert_eq!(note, expected);
            assert!(note.width() <= 54);
        }
        let narrow = effects_note(Language::En, &effects, 24).unwrap();
        assert!(narrow.ends_with(", +1"), "{narrow}");
        assert!(narrow.width() <= 24, "{narrow}");
        assert_eq!(part_name(Language::En, "hand_l"), Some("L hand"));
        assert_eq!(part_name(Language::En, "num_bp"), None);
    }
}
