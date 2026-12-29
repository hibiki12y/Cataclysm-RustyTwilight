//! The body powers as list data. The rules are in
//! `world::mutations::powers::body` of the core.
use crt_core::{BodyPower, Meal, Point, ShellForm, World};

use super::{
    panels::{ListPanel, PanelRow},
    Language,
};
use crate::controls::{PanelMenu, Session};

pub(crate) const ID: &str = "body-powers";
/// The rows of the actions. A switch uses its place in `BodyPower::ALL` + 1.
pub(crate) const SHELL: u64 = 100;
pub(crate) const GRAZE: u64 = 101;
pub(crate) const NECTAR: u64 = 102;
pub(crate) const HIBERNATE: u64 = 103;

pub(crate) fn power_name(language: Language, power: BodyPower) -> &'static str {
    let (ko, en) = match power {
        BodyPower::Hibernate => ("동면", "Hibernation"),
        BodyPower::Ruminant => ("되새김동물", "Ruminant"),
        BodyPower::Grazer => ("방목가축", "Grazer"),
        BodyPower::Proboscis => ("모기 주둥이", "Proboscis"),
        BodyPower::BeakHum => ("벌새 부리", "Hummingbird beak"),
        BodyPower::WingsBird => ("새 날개", "Bird wings"),
        BodyPower::WingsBat => ("박쥐 날개", "Bat wings"),
        BodyPower::WingsButterfly => ("나비 날개", "Butterfly wings"),
    };
    language.text(ko, en)
}

/// Where the flower is: the first square in reach that can be drunk from.
pub(crate) fn flower(world: &World) -> Option<Point> {
    let here = world.player();
    let near = |at: u16| [at, at.wrapping_sub(1), at + 1];
    near(here.y)
        .into_iter()
        .flat_map(|y| near(here.x).into_iter().map(move |x| Point { x, y }))
        .find(|&at| world.nectar_ready(at))
}

fn graze_reason(language: Language, error: &str) -> &'static str {
    let (ko, en) = match error {
        "You're too full to graze." => ("너무 배불러 먹을 수 없습니다.", "You are too full."),
        "This grass is too short to graze." => ("풀이 너무 짧습니다.", "The grass is too short."),
        "This grass is dead and too mangled for you to graze." => (
            "풀이 죽고 짓뭉개졌습니다.",
            "The grass is dead and mangled.",
        ),
        "This grass is tainted with paint and thus inedible." => {
            ("페인트가 묻어 먹을 수 없습니다.", "Paint taints the grass.")
        }
        _ => ("발밑에 뜯을 것이 없습니다.", "Nothing to eat underfoot."),
    };
    language.text(ko, en)
}

pub(crate) fn list(game: &Session, _: &PanelMenu, language: Language) -> ListPanel {
    let tr = |ko, en| language.text(ko, en);
    let world = &game.mission.world;
    let mut list = ListPanel::new(ID, tr("몸 능력", "Body powers"));
    let row = |id, name: &str, state: &str, detail: &str, enabled| {
        let mut row = PanelRow::new(id, [name.to_owned(), state.to_owned()]);
        row.detail = detail.into();
        row.enabled = enabled;
        row
    };
    for (place, power) in (1..).zip(BodyPower::ALL) {
        if !world.body_powers().any(|held| held == power) {
            continue;
        }
        let on = world.body_power_on(power);
        let cost = power.stamina();
        let tired = !on
            && cost > 0
            && world
                .survivor()
                .is_some_and(|s| s.stamina <= 1000 || s.stamina < cost);
        let detail = if tired {
            tr("너무 지쳤습니다.", "You are too exhausted.").to_owned()
        } else if cost > 0 {
            format!("{}: {cost}", tr("기력 소모", "Stamina cost"))
        } else {
            tr("켜고 끕니다.", "Switches on and off.").to_owned()
        };
        let state = if on {
            tr("켜짐", "on")
        } else {
            tr("꺼짐", "off")
        };
        list.rows.push(row(
            place,
            power_name(language, power),
            state,
            &detail,
            !tired,
        ));
    }
    if let Some(form) = world.shell_form() {
        let state = match form {
            ShellForm::Subdermal => tr("피하 갑각", "subdermal"),
            ShellForm::Chimera => tr("키메라 갑각", "chimera"),
        };
        let detail = tr("다른 모습으로 바꿉니다.", "Changes to the other form.");
        list.rows.push(row(
            SHELL,
            tr("갑각 바꾸기", "Change armor"),
            state,
            detail,
            true,
        ));
    }
    let on = |power| world.body_power_on(power);
    if on(BodyPower::Ruminant) || on(BodyPower::Grazer) {
        let preview = world.graze_preview();
        let detail = match &preview {
            Ok(Meal::Grass) => tr("발밑의 풀을 뜯습니다.", "Eat the grass here.").to_owned(),
            Ok(Meal::Underbrush) => tr("덤불 잎을 먹습니다.", "Eat the leaves here.").to_owned(),
            Err(error) => graze_reason(language, &error.to_string()).to_owned(),
        };
        list.rows.push(row(
            GRAZE,
            tr("여기서 뜯어먹기", "Graze here"),
            "",
            &detail,
            preview.is_ok(),
        ));
    }
    if on(BodyPower::Proboscis) || on(BodyPower::BeakHum) {
        let ready = flower(world).is_some();
        let detail = if ready {
            tr("꽃을 골라 꿀을 마십니다.", "Choose a flower to drink.")
        } else {
            tr(
                "곁에 마실 꽃이 없거나 배가 부릅니다.",
                "No flower in reach, or you are full.",
            )
        };
        list.rows.push(row(
            NECTAR,
            tr("꿀 마시기", "Drink nectar"),
            "",
            detail,
            ready,
        ));
    }
    if on(BodyPower::Hibernate) {
        let detail = if world.hibernation_ready() {
            tr("이레 동안 잠듭니다.", "Sleep for seven days.")
        } else {
            tr(
                "배와 물이 거의 가득해야 합니다. 열 시간만 잡니다.",
                "Needs to be nearly full. Ten hours only.",
            )
        };
        list.rows.push(row(
            HIBERNATE,
            tr("동면에 들기", "Hibernate"),
            "",
            detail,
            true,
        ));
    }
    list.action('.', tr("하기", "Do it"));
    list
}
