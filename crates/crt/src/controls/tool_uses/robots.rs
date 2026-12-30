//! BN `iuse::robotcontrol`: the menus of a control laptop.

use anyhow::{ensure, Result};
use crt_core::{RobotDenial, RobotLine, World};

use super::screens::{Page, Pick, Screen};
use crate::{
    controls::{
        panels::{After, Said, Step},
        Session,
    },
    messages::Message,
    view::{marks::Tone, names::said_languages, Language},
};

pub(super) const SCREEN: Screen = Screen {
    refused: |world, item| {
        let (ko, en) = match world.robot_denial(item)? {
            RobotDenial::Dead => {
                let kind = world.instance(item)?.kind;
                let name = |language| crate::view::names::said_name(language, world, kind);
                return Some((
                    format!("{}의 배터리가 다 되었습니다.", name(Language::Ko)),
                    format!("The {}'s batteries are dead.", name(Language::En)),
                ));
            }
            RobotDenial::Illiterate => (
                "컴퓨터 화면을 읽을 수 없습니다.",
                "You cannot read a computer screen.",
            ),
            RobotDenial::NeedsGlasses => (
                "화면을 보려면 원시용 안경을 착용해야 합니다.",
                "You'll need to put on reading glasses before you can see the screen.",
            ),
        };
        Some((ko.to_owned(), en.to_owned()))
    },
    page,
    choose,
};

const HACK: u64 = 1;
const PASSIVE: u64 = 2;
const COMBAT: u64 = 3;
/// The robots by slot, and the question about one that is too hard.
const ROBOTS: u64 = 1 << 20;
const SURE: u64 = 1 << 21;

fn page(page: &mut Page) -> Option<()> {
    let language = page.language;
    let world = page.world;
    match page.target {
        0 => {
            page.title("hackPRO에 어서오세요!:", "Welcome to hackPRO!:");
            page.row(
                HACK,
                "IFF 프로토콜 무효화하기",
                "Prepare IFF protocol override",
            );
            page.row(
                PASSIVE,
                "우호적 로봇을 비활성 모드로 변경",
                "Set friendly robots to passive mode",
            );
            page.row(
                COMBAT,
                "우호적 로봇을 전투 모드로 변경",
                "Set friendly robots to combat mode",
            );
        }
        HACK => {
            page.title("해킹할 말단을 선택하세요.", "Choose an endpoint to hack.");
            for robot in world.hackable_robots() {
                let name = language.monster_name_by_id(world.map().catalog(), &robot.kind);
                let place = robot.position.map_or("", |at| {
                    let way = crt_core::look_bearing(world.player(), at);
                    crate::view::devices::way(language, way)
                });
                page.cells(ROBOTS + robot.slot as u64, [name, place]);
            }
        }
        target if (SURE..SURE << 1).contains(&target) => {
            let slot = (target - SURE) as usize;
            let robots = world.hackable_robots();
            let robot = robots.iter().find(|robot| robot.slot == slot)?;
            let name = language.monster_name_by_id(world.map().catalog(), &robot.kind);
            let ko = format!("컴퓨터 기술과 지능이 너무 낮아 {name}의 피아식별 프로토콜을 절대로 덮어쓸 수 없습니다.");
            let en = format!(
                "Your computer skill and intelligence are too low to ever override the {name}."
            );
            page.title("그래도 시도합니까?", "Try anyway?");
            page.text(vec![language.text(&ko, &en).to_owned()]);
            page.query_yn(target + (SURE << 1));
        }
        _ => return None,
    }
    Some(())
}

fn choose(game: &mut Session, pick: &Pick) -> Result<Step> {
    let &Pick { item, target, .. } = pick;
    let world = &mut game.mission.world;
    let lines = match target {
        HACK if !world.hackable_robots().is_empty() => return pick.open(HACK),
        HACK => world.search_robots(item)?,
        PASSIVE | COMBAT => world.order_robots(item, target == PASSIVE)?,
        _ => {
            let sure = target >= SURE << 1;
            let slot = target & (ROBOTS - 1);
            ensure!(sure || target == ROBOTS + slot, "no such row");
            let robots = world.hackable_robots();
            let robot = robots.iter().find(|robot| robot.slot as u64 == slot);
            match robot {
                Some(robot) if robot.hopeless && !sure => return pick.open(SURE + slot),
                Some(robot) => world.hack_robot(item, robot.slot)?,
                None => {
                    let gone = Message::new(Tone::Plain, LOST.0, LOST.1);
                    return Err(Said(gone).into());
                }
            }
        }
    };
    let world = &game.mission.world;
    let told = |language| said(world, &lines, language);
    let [ko, en] = said_languages().map(told);
    let message = Message::new(Tone::Plain, &ko, &en);
    game.tell(message);
    Ok(Step::Then(After::Map))
}

const LOST: (&str, &str) = (
    "목표 상실. 피아식별 덮어쓰기 실패.",
    "Target lost.  IFF override failed.",
);

fn said(world: &World, lines: &[RobotLine], language: Language) -> String {
    let name = |kind: &str| {
        language
            .monster_name_by_id(world.map().catalog(), kind)
            .to_owned()
    };
    let one = |line: &RobotLine| {
        let (ko, en) = match line {
            RobotLine::NoEnemies => (
                "사정거리 안에 적대적인 로봇 없음.".into(),
                "No enemy robots in range.".into(),
            ),
            RobotLine::NoFriends => (
                "조종 중인 로봇이 없습니다.".into(),
                "You are not commanding any robots.".into(),
            ),
            RobotLine::Passive(kind) => (
                format!(
                    "따라오는 {}이(가) 패시브 모드로 변경되었습니다.",
                    name(kind)
                ),
                format!("A following {} goes into passive mode.", name(kind)),
            ),
            RobotLine::Combat(kind) => (
                format!("따라오는 {}이(가) 전투 모드로 변경되었습니다.", name(kind)),
                format!("A following {} goes into combat mode.", name(kind)),
            ),
            RobotLine::Lost => (LOST.0.into(), LOST.1.into()),
            RobotLine::Starts(kind) => (
                format!(
                    "{}을(를) 재프로그래밍해 당신의 아군으로 삼으려 시도합니다.",
                    name(kind)
                ),
                format!("You start reprogramming the {} into an ally.", name(kind)),
            ),
            RobotLine::Attack(kind) => (
                format!("{}에게 오버라이드 공격을 행합니다.", name(kind)),
                format!("You unleash your override attack on the {}.", name(kind)),
            ),
            RobotLine::Overridden(kind) => (
                format!("{}의 피아식별 프로토콜을 덮어썼습니다.", name(kind)),
                format!(
                    "You successfully override the {}'s IFF protocols!",
                    name(kind)
                ),
            ),
            RobotLine::ShortCircuit(kind) => (
                format!(
                    "{}을(를) 재프로그래밍하려 시도하자 합선이 일어납니다!",
                    name(kind)
                ),
                format!(
                    "The {} short circuits as you attempt to reprogram it!",
                    name(kind)
                ),
            ),
            RobotLine::TurnsFriendly => (
                "…그리고 당신을 아군으로 인지합니다!".into(),
                "…and turns friendly!".into(),
            ),
            RobotLine::Refuses => (
                "…그렇지만 당신을 아군으로 인지하지 않습니다!".into(),
                "…but the robot refuses to acknowledge you as an ally!".into(),
            ),
        };
        let (ko, en): (String, String) = (ko, en);
        language.text(&ko, &en).to_owned()
    };
    lines.iter().map(one).collect::<Vec<_>>().join(" ")
}
