//! Switch the body powers and use them. The rules are in
//! `world::mutations::powers::body` of the core.
use anyhow::{bail, Context, Result};
use crt_core::{BodyPower, Meal, Point};

use super::{
    panels::{Deed, PanelDef, Step},
    Session,
};
use crate::{
    messages::Message,
    view::{
        body::{list, power_name, GRAZE, HIBERNATE, ID, NECTAR, SHELL},
        marks::Tone,
        Language,
    },
};

const REFUSED_KO: &str = "몸이 그것을 받아들이지 않습니다.";
const REFUSED_EN: &str = "Ugh, your body will not take that!";

pub(crate) const PANEL: PanelDef = PanelDef {
    id: ID,
    key: None,
    label: ("몸 능력", "Body powers"),
    available: |game| {
        let world = &game.mission.world;
        !game.mission.phase.finished()
            && (world.body_powers().next().is_some() || world.shell_form().is_some())
    },
    open: |_| Step::Free,
    content: list,
    choose,
};

fn tell(game: &mut Session, ko: &str, en: &str) {
    game.tell(Message::new(Tone::Good, ko, en));
}

fn choose(game: &mut Session, row: u64, deed: &Deed) -> Result<Step> {
    let world = &mut game.mission.world;
    match (row, deed) {
        (NECTAR, Deed::Act('.')) => {
            return Ok(Step::Square {
                from: world.player(),
            })
        }
        (NECTAR, &Deed::Square(at)) => drink(game, at)?,
        (SHELL, Deed::Act('.')) => {
            world.morph_shell()?;
            tell(game, "갑각이 바뀝니다.", "Your armor changes.");
        }
        (GRAZE, Deed::Act('.')) => {
            let refused = world.graze_refused();
            let (ko, en) = match world.graze()? {
                _ if refused => (REFUSED_KO, REFUSED_EN),
                Meal::Grass => ("잔디를 뜯어먹었습니다.", "You eat the grass."),
                Meal::Underbrush => ("덤불을 먹었습니다.", "You eat the underbrush."),
            };
            tell(game, ko, en);
        }
        (HIBERNATE, Deed::Act('.')) => {
            if world.hibernate()? {
                tell(game, "동면에서 깨어납니다.", "You leave hibernation.");
            } else {
                tell(
                    game,
                    "동면을 시작하려면 허기와 갈증을 충분히 채운 상태여야 합니다.",
                    "You need to be nearly full of food and water to enter hibernation.",
                );
            }
        }
        (row, Deed::Act('.')) => {
            let power = usize::try_from(row)
                .ok()
                .and_then(|row| BodyPower::ALL.get(row.checked_sub(1)?))
                .copied()
                .context("no such power")?;
            world.toggle_body_power(power)?;
            let on = world.body_power_on(power);
            let text = |language: Language| {
                let state = if on {
                    language.text("켰습니다", "on")
                } else {
                    language.text("껐습니다", "off")
                };
                format!("{}: {state}", power_name(language, power))
            };
            let (ko, en) = (text(Language::Ko), text(Language::En));
            tell(game, &ko, &en);
        }
        _ => bail!("no such action"),
    }
    Ok(Step::Changed)
}

fn drink(game: &mut Session, at: Point) -> Result<()> {
    let report = game.mission.world.drink_nectar(at)?;
    let (ko, en) = if report.refused {
        (REFUSED_KO, REFUSED_EN)
    } else if report.poppy {
        (
            "천천히 꽃에서 꿀을 빨아먹습니다.",
            "You slowly suck up the nectar.",
        )
    } else {
        ("꽃에서 꿀을 빨아먹습니다.", "You drink some nectar.")
    };
    tell(game, ko, en);
    Ok(())
}

#[cfg(test)]
mod tests;
