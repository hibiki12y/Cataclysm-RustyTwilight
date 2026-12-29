//! BN's question when the survivor switches the minirose on: detonate it now,
//! or arm its dead man's switch.

use anyhow::{bail, ensure, Result};

use super::{
    panels::{Deed, PanelDef, Step},
    Session,
};
use crate::{
    messages::Message,
    view::{
        marks::Tone,
        panels::{ListPanel, PanelRow},
        Language,
    },
};

pub(super) const ID: &str = "minirose";

pub(crate) const PANEL: PanelDef = PanelDef {
    id: ID,
    key: None,
    label: ("미니어처 로즈", "Minirose"),
    available: |game| game.mission.world.minirose_asks() && !game.mission.phase.finished(),
    open: |_| Step::Free,
    content: |_, _, language| list(language),
    choose,
};

fn list(language: Language) -> ListPanel {
    let tr = |ko, en| language.text(ko, en);
    let mut list = ListPanel::new(
        ID,
        tr(
            "미니 로즈를 지금 터뜨릴까요?",
            "Detonate your minirose CBM now?",
        ),
    );
    list.rows = [
        tr(
            "아니요, 사망 장치를 겁니다",
            "No, arm the dead man's switch",
        ),
        tr("예, 지금 터뜨립니다", "Yes, detonate now"),
    ]
    .into_iter()
    .zip(1..)
    .map(|(text, id)| PanelRow::new(id, [text]))
    .collect();
    list.action('a', tr("고르기", "Choose"));
    list
}

fn choose(game: &mut Session, row: u64, deed: &Deed) -> Result<Step> {
    if *deed != Deed::Act('.') && *deed != Deed::Act('a') {
        bail!("no such action");
    }
    let world = &mut game.mission.world;
    ensure!(world.minirose_asks(), "the minirose does not ask");
    match row {
        1 => {
            world.set_bionic("bio_minirose", true)?;
            game.tell(Message::new(
                Tone::Plain,
                "미니어처 로즈의 데드맨 스위치를 활성화시킵니다.",
                "You arm the dead man's switch of minirose.",
            ));
        }
        2 => world.detonate_minirose()?,
        _ => bail!("no such answer"),
    }
    Ok(Step::Changed)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        client::tests::{campaign, checkout},
        controls::Mode,
        mission::CampaignRules,
        view::View,
    };
    use crt_core::{MapSpec, Point, Survivor, Wave, World};
    use unicode_width::UnicodeWidthStr;

    fn implanted() -> Session<'static> {
        let mut game = campaign(CampaignRules::default(), None);
        let data = &checkout().0;
        let spec: MapSpec = serde_json::from_value(serde_json::json!({
            "rows":vec![".".repeat(24);24],"fill_ter":"t_floor"
        }))
        .unwrap();
        let mut world = World::new(spec.build(data).unwrap(), Point { x: 10, y: 10 }).unwrap();
        world.enable_wave(Wave::CURRENT).unwrap();
        world.set_survivor(Survivor::new(data)).unwrap();
        world.seed_combat(42);
        world.enable_injuries().unwrap();
        world.enable_combat().unwrap();
        world.enable_ranged().unwrap();
        world.enable_needs().unwrap();
        world.enable_mutations(&[]).unwrap();
        world
            .enable_bionics(&["bio_minirose", "bio_power_storage"], 1000)
            .unwrap();
        game.mission.world = world;
        game
    }

    /// Switching the implant on in the powers screen asks first, in both
    /// languages and both sizes. Each answer does what BN's answer does.
    #[test]
    fn switching_the_minirose_on_asks_first() {
        for answer in [1, 2] {
            let mut game = implanted();
            game.begin_powers().unwrap();
            game.powers_key('b').unwrap();
            let index = game
                .mission
                .world
                .installed_bionics()
                .position(|(b, _)| b.id == "bio_minirose")
                .unwrap();
            for _ in 0..index {
                game.powers_key('j').unwrap();
            }
            game.powers_key('.').unwrap();
            assert!(game.mode == Mode::Panel && game.panel.id == ID);
            for (cols, rows) in [(56, 21), (80, 24)] {
                for language in [Language::Ko, Language::En] {
                    let color = false;
                    let frame = View { language, color }.frame(&game, cols, rows);
                    let ask = language.text("지금 터뜨릴까요", "Detonate your minirose");
                    assert!(frame.contains(ask), "{frame}");
                    assert!(frame.lines().all(|l| l.width() <= usize::from(cols)));
                }
            }
            game.choose(ID, answer, Deed::Act('a')).unwrap();
            let world = &game.mission.world;
            assert_eq!(world.bionic_active("bio_minirose"), answer == 1);
            assert_eq!(world.has_bionic("bio_minirose"), answer == 1);
            assert_eq!(game.mission.phase.finished(), answer == 2);
        }
    }

    /// What: a survivor who dies in a list still sets off an armed switch.
    /// How: arm it, take the last hit point and press a key of a list.
    #[test]
    fn a_death_outside_an_action_fires_the_switch() {
        let mut game = implanted();
        game.mission.world.set_bionic("bio_minirose", true).unwrap();
        game.mission
            .world
            .injure(crt_core::BodyPart::Torso, 1000)
            .unwrap();
        assert_eq!(game.mission.world.hp(), 0);
        assert!(game.mission.world.has_bionic("bio_minirose"));
        game.key('i').unwrap();
        assert!(!game.mission.world.has_bionic("bio_minirose"));
    }
}
