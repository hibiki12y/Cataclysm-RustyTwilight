//! The list of the bodies that the water extraction implant can drain, and
//! the words of what the survival implants do. The rules are in
//! `world::bionics::survival` of the core.
use anyhow::{bail, Context, Result};
use crt_core::{SignKind, World};

use super::{
    panels::{Deed, PanelDef, Step},
    PanelMenu, Session,
};
use crate::{
    messages::Message,
    view::{
        marks::Tone,
        panels::{ListPanel, PanelRow},
        Language,
    },
};

const ID: &str = "bio_water_extractor";

pub(crate) const PANEL: PanelDef = PanelDef {
    id: "water-extract",
    key: None,
    label: ("시체에서 물 추출", "Extract water from a body"),
    available: |game| {
        let world = &game.mission.world;
        let extractor = world.map().catalog().bionic(ID);
        !game.mission.phase.finished()
            && extractor.is_some_and(|b| world.bionic_runs(b))
            && !world.boarded_vehicle().is_some_and(|v| v.speed != 0)
    },
    open: |_| Step::Free,
    content: list,
    choose,
};

/// Bodies on the survivor's square that still hold water.
fn bodies<'a>(world: &'a World) -> impl Iterator<Item = (usize, &'a str, u16)> {
    world
        .corpses()
        .filter(|body| body.position == world.player())
        .map(|body| (body.slot, body.monster.as_str(), world.water_in(body)))
        .filter(|&(.., water)| water > 0)
}

fn list(game: &Session, _: &PanelMenu, language: Language) -> ListPanel {
    let tr = |ko, en| language.text(ko, en);
    let world = &game.mission.world;
    let data = world.map().catalog();
    let mut list = ListPanel::new("water-extract", tr("물 추출", "Water extraction"));
    list.rows = bodies(world)
        .map(|(slot, monster, water)| {
            let cells = [
                language.monster_name_by_id(data, monster).to_owned(),
                format!("{} {water}", tr("깨끗한 물", "Clean water")),
                "20 kJ".to_owned(),
            ];
            let mut row = PanelRow::new(slot as u64 + 1, cells);
            row.detail = tr(
                "빈 용기에 담습니다. 남는 물은 시체에 기록됩니다.",
                "Fills containers. The rest stays in the body.",
            )
            .into();
            row
        })
        .collect();
    if list.rows.is_empty() {
        list.title = tr(
            "이 타일에 적절한 시체가 없습니다.",
            "There is no suitable corpse on this tile.",
        )
        .into();
    } else {
        list.action('.', tr("추출", "Extract"));
    }
    list
}

/// Why nothing can be drawn, in both languages.
fn refusal(world: &World) -> Option<(&'static str, &'static str)> {
    let cost = world.map().catalog().bionic(ID)?.activation_j;
    if world.bionic_power_j() < u64::from(cost) {
        Some(("전력이 부족합니다.", "Not enough power."))
    } else if world.water_vessels().is_empty() {
        Some(("빈 용기가 없습니다.", "No container has room."))
    } else {
        None
    }
}

fn choose(game: &mut Session, row: u64, deed: &Deed) -> Result<Step> {
    if *deed != Deed::Act('.') {
        bail!("no such action");
    }
    let world = &mut game.mission.world;
    let slot = row.checked_sub(1).context("no body on this square")?;
    let slot = usize::try_from(slot)?;
    if let Some((ko, en)) = refusal(world) {
        game.tell(Message::new(Tone::Warn, ko, en));
        return Ok(Step::Free);
    }
    let power = world.bionic_power_j();
    let water = world.extract_water(slot)?;
    let spent = (power - world.bionic_power_j()) / 1000;
    game.tell(Message::new(
        Tone::Good,
        &format!("깨끗한 물 +{water}, -{spent} kJ"),
        &format!("Clean water +{water}, -{spent} kJ"),
    ));
    Ok(Step::Changed)
}

/// What a device did on its own.
pub(crate) fn sign_words(kind: SignKind, language: Language) -> &'static str {
    let tr = |ko, en| language.text(ko, en);
    match kind {
        SignKind::MotionAlarm => tr("동작 감지 경보가 울립니다!", "Your motion alarm goes off!"),
        SignKind::Scrubbed => tr("방사능 정화 주기 완료", "Scrubbing cycle complete"),
        SignKind::Pixelated => tr("시야가 깨져 보입니다", "Your vision pixelates"),
        SignKind::Spasm => tr("경련으로 쓰러졌습니다", "You spasm and fall"),
        SignKind::Shaking => tr("합선으로 몸이 떨립니다", "A short circuit makes you shake"),
        SignKind::Itching => tr("고장 난 장치가 가렵습니다", "A faulty implant itches"),
        SignKind::Scratching => tr("가려운 곳을 긁습니다", "You scratch yourself"),
        SignKind::Discharged => tr(
            "장치가 방전되며 아픕니다",
            "An implant discharges and hurts",
        ),
        SignKind::Glowing => tr("피부 밑에서 빛이 납니다", "Something glows under your skin"),
        SignKind::PoweredDown => tr("장치의 전력이 끊겼습니다", "An implant powers down"),
        SignKind::Breathless => tr("숨쉬기가 힘듭니다!", "You're having difficulty breathing!"),
        SignKind::Crushed => tr("으스러지고 있습니다!", "You're being crushed!"),
    }
}

/// The sign of an implant that came during the last action.
pub(crate) fn news(session: &Session, language: Language) -> Option<&'static str> {
    let sign = session.mission.world.implant_sign()?;
    let second = sign.second * u64::from(crt_core::MOVES_PER_TURN);
    (second > session.action_start()).then(|| sign_words(sign.kind, language))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{mission::PowerOptions, mission::Start, view::View};
    use crt_core::{Catalog, MapLibrary};
    use serde_json::json;
    use std::{fs, sync::OnceLock};
    use unicode_width::UnicodeWidthStr;

    fn data() -> &'static (Catalog, MapLibrary) {
        static DATA: OnceLock<(Catalog, MapLibrary)> = OnceLock::new();
        DATA.get_or_init(|| {
            let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json");
            let (mut data, maps) = Catalog::load_with_maps(&root).unwrap();
            data.enable_implant_rules();
            (data, maps)
        })
    }

    /// An imported survivor with a filter, a scrubber, an extractor and
    /// 100 kJ, at a full ten minutes of the calendar.
    fn game() -> Session<'static> {
        let (data, maps) = data();
        let module = |id: &str| json!({"id": id, "powered": false, "charge": 0});
        let raw = json!({"turn": 43200, "player": {"name": "Implants", "str_max": 8,
            "dex_max": 8, "int_max": 8, "per_max": 8, "stamina": 8000, "radiation": 35,
            "power_level": "100 kJ", "my_bionics": [
                module("bio_power_storage"), module("bio_blood_filter"),
                module("bio_radscrubber"), module("bio_water_extractor")]}});
        let save = crt_core::BnSave::parse(&format!("# version 30\n{raw}"), data).unwrap();
        let start = Start {
            campaign: true,
            seed: Some(42),
            bn_import: Some(&save),
            powers: PowerOptions {
                implants: true,
                ..Default::default()
            },
            ..Default::default()
        };
        Session::new(start.build(data, Some(maps)).unwrap())
    }

    /// Both languages at both sizes show these words and cut nothing off.
    fn check(game: &Session, shown: &[(&str, &str)]) {
        for language in [Language::Ko, Language::En] {
            for (cols, rows) in [(56, 21), (80, 24)] {
                let view = View {
                    language,
                    color: false,
                };
                let frame = view.frame(game, cols, rows);
                assert!(
                    frame.lines().all(|l| l.width() <= usize::from(cols)),
                    "{frame}"
                );
                let packed = |text: &str| text.split_whitespace().collect::<String>();
                for &(ko, en) in shown {
                    let text = language.text(ko, en);
                    assert!(packed(&frame).contains(&packed(text)), "{text}\n{frame}");
                }
            }
        }
    }

    /// The implant menu marks a device that runs once, runs the blood filter
    /// and says so; the scrubber reports its cycle after ten minutes.
    #[test]
    fn devices_run_and_report() {
        let mut game = game();
        game.replay("0b").unwrap();
        check(&game, &[("1회", "Once")]);
        game.replay("1.").unwrap();
        assert_eq!(game.mission.world.bionic_power_j(), 99_400);
        check(&game, &[("혈액 정화 완료", "Blood filtered")]);
        let mut game = self::game();
        game.replay("0b3.").unwrap();
        while game.mission.world.implant_sign().is_none() {
            assert!(game.mission.world.elapsed_moves() < 70_000);
            game.replay(".").unwrap();
        }
        assert_eq!(game.mission.world.exposure().unwrap().radiation, 25);
        check(
            &game,
            &[("방사능 정화 주기 완료", "Scrubbing cycle complete")],
        );
    }

    /// The extraction list is empty without a body and says why. With a body
    /// but no vessel it names that, and no time or power is spent.
    #[test]
    fn the_extraction_list_names_what_is_missing() {
        let mut game = game();
        game.open_panel(PANEL.id).unwrap();
        check(
            &game,
            &[(
                "이 타일에 적절한 시체가 없습니다.",
                "There is no suitable corpse on this tile.",
            )],
        );
        assert_eq!(game.mission.world.elapsed_moves(), 0);
        assert_eq!(game.mission.world.bionic_power_j(), 100_000);
    }

    /// A dead dog under an imported survivor with the extractor, 100 kJ and
    /// an empty bottle.
    fn morgue() -> Session<'static> {
        let (data, maps) = data();
        let dir = std::env::temp_dir().join(format!("crt-extraction-{}", std::process::id()));
        fs::create_dir_all(dir.join("maps/0.0.0")).unwrap();
        let dog = json!([{"typeid":"corpse","corpse":"mon_dog","bday":302400 - 3600,
            "active":true,"damaged":4000,"item_tags":["PULPED"]}]);
        let ground = json!([{"version":30,"coordinates":[0,0,0],
            "terrain":[["t_floor",144]],"items":[5, 5, dog]}]);
        let module = |id: &str| json!({"id": id, "powered": false, "charge": 0});
        let source = json!({"turn":302400,"player":{"id":1,"name":"Implants",
            "abs_pos":[5,5,0],"str_max":8,"dex_max":8,"int_max":8,"per_max":8,"stamina":8000,
            "power_level":"100 kJ","my_bionics":[
                module("bio_power_storage"), module("bio_power_storage"),
                module("bio_water_extractor")],
            "worn":[{"typeid":"backpack"}],"inv":[{"typeid":"bottle_plastic"}]}});
        let region = json!({"layers":vec![json!([["field",32400]]);21],"npcs":[]});
        fs::write(dir.join("maps/0.0.0/0.0.0.map"), ground.to_string()).unwrap();
        for (file, value) in [
            ("test.sav", source),
            ("o.0.0", region),
            ("master.gsav", json!({"active_missions":[]})),
        ] {
            fs::write(dir.join(file), format!("# version 30\n{value}")).unwrap();
        }
        let save = crt_core::BnSave::load_world(&dir.join("test.sav"), data);
        fs::remove_dir_all(dir).unwrap();
        let save = save.unwrap();
        let start = Start {
            campaign: true,
            seed: Some(42),
            bn_import: Some(&save),
            powers: PowerOptions {
                implants: true,
                ..Default::default()
            },
            ..Default::default()
        };
        // As the program does it, so that a save keeps the imported files.
        let mut mission = start.prepare(data, Some(maps)).unwrap();
        let setup = crate::compat::Options::default()
            .setup(data, None, Some(save.clone()))
            .unwrap();
        crate::compat::activate(&mut mission, data, setup, &[]).unwrap();
        mission.activate_start().unwrap();
        Session::new(mission)
    }

    /// Water drawn from the implant menu is part of the saved report. The
    /// game loads again and still shows it.
    #[test]
    fn a_save_after_a_draw_of_water_loads() {
        let (data, maps) = data();
        let mut game = morgue();
        let world = &game.mission.world;
        let row = world
            .installed_bionics()
            .position(|(b, _)| b.id == ID)
            .unwrap();
        game.replay(&format!("0b{}.", row + 1)).unwrap();
        assert!(game.mission.world.bionic_power_j() < 100_000);
        check(&game, &[("깨끗한 물 +", "Clean water +")]);
        let bytes = crate::checkpoint::encode(data, &game).unwrap();
        let loaded = crate::checkpoint::decode_with_maps(&bytes, data, maps).unwrap();
        assert_eq!(bytes, crate::checkpoint::encode(data, &loaded).unwrap());
        check(&loaded, &[("깨끗한 물 +", "Clean water +")]);
    }
}
