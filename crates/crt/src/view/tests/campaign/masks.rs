//! A prepared filter belongs to one physical mask, even after a search or reload.

use super::*;
use crate::{checkpoint, mission::CampaignRules};
use crt_core::FieldKind;

fn survivor() -> serde_json::Value {
    serde_json::json!({"turn":43200, "player":{
        "name":"Lin", "str_max":8, "dex_max":8, "int_max":8, "per_max":8, "stamina":8000,
        "worn":[{"typeid":"backpack"},{"typeid":"mask_gas","charges":5}],
        "inv":[{"typeid":"mask_gas_xl","charges":2},{"typeid":"mask_filter","charges":0}]
    }})
}

fn outfit(rules: CampaignRules) -> Session<'static> {
    let (data, _) = populated_catalog();
    let raw = survivor();
    let save = crt_core::BnSave::parse(&format!("# version 30\n{raw}"), data).unwrap();
    imported_campaign(
        save,
        Start {
            campaign_rules: rules,
            hazard: Some((FieldKind::ToxicGas, 1)),
            ..Default::default()
        },
    )
}

fn carried(game: &Session, name: &str) -> u64 {
    let world = &game.mission.world;
    world
        .instances()
        .find(|it| it.position.is_none() && world.item_id(it.kind) == name)
        .unwrap()
        .id
}

fn prompt(game: &Session, available: bool) {
    screens(game, |lang, screen| {
        assert_eq!(
            screen.contains(lang.text("A 필터 준비", "A prepare filter")),
            available,
            "{screen}"
        );
        assert_eq!(
            lang.actions(game)
                .1
                .contains(&('a', lang.text("필터 준비", "Prepare filter"))),
            available,
            "{screen}"
        );
    });
}

/// Use a search to select the worn mask. Its zero-time preparation must
/// survive a reload, and a turn in toxic gas must advance only its filter.
#[test]
fn gas_mask_selection_and_first_exposure_survive_a_checkpoint() {
    let (data, maps) = populated_catalog();
    let mut game = outfit(CampaignRules::FungalInfection);
    let worn = carried(&game, "mask_gas");
    let other = carried(&game, "mask_gas_xl");
    game.replay(";/mask_gas.").unwrap();
    prompt(&game, true);
    shows(
        &game,
        &[("5/100", "5/100"), ("흡수 0/100", "Absorbed 0/100")],
    );
    game.key('a').unwrap();
    assert_eq!(game.commands(), format!(";{worn}a"));
    assert_eq!(game.mission.world.elapsed_moves(), 0);
    shows(&game, &[("필터를 준비했습니다.", "Mask filter ready.")]);
    game.replay(&format!(";{worn}")).unwrap();
    prompt(&game, false);
    assert!(game.key('a').is_err());
    let bytes = checkpoint::encode(data, &game).unwrap();
    let mut copy = checkpoint::decode_with_maps(&bytes, data, maps).unwrap();
    for run in [&mut game, &mut copy] {
        prompt(run, false);
        shows(run, &[("필터 사용 중", "Filter in use")]);
        run.replay(&format!(";.;{worn}")).unwrap();
        shows(run, &[("흡수 15/100", "Absorbed 15/100")]);
        let report = crate::report(&run.mission);
        let item = report["item_instances"]
            .as_array()
            .unwrap()
            .iter()
            .find(|it| it["instance"] == worn)
            .unwrap();
        assert_eq!(item["tool_charges"], 5);
        assert_eq!(
            item["gas_mask"],
            serde_json::json!({"active":true, "absorbed":15})
        );
        assert!(!run.mission.world.gas_mask(other).unwrap().active);
    }
    assert_eq!(
        checkpoint::encode(data, &game).unwrap(),
        checkpoint::encode(data, &copy).unwrap()
    );
}

fn cowl(charges: u32) -> Session<'static> {
    let (data, _) = populated_catalog();
    let mut raw = survivor();
    raw["player"]["worn"][1] = serde_json::json!({"typeid":"helmet_scavenger","charges":charges});
    let save = crt_core::BnSave::parse(&format!("# version 30\n{raw}"), data).unwrap();
    imported_campaign(
        save,
        Start {
            campaign_rules: CampaignRules::FungalInfection,
            ..Default::default()
        },
    )
}

/// A scavenger cowl spends one charge on preparation. Check the displayed
/// cost against the next inventory screen and the zero-time checkpoint.
#[test]
fn scavenger_cowl_shows_the_charge_spent_when_preparing() {
    let (data, maps) = populated_catalog();
    let mut game = cowl(100);
    let hood = carried(&game, "helmet_scavenger");
    game.replay(&format!(";{hood}")).unwrap();
    prompt(&game, true);
    shows(
        &game,
        &[
            ("100/100", "100/100"),
            ("잔량 −1", "Charges −1"),
            ("흡수 0/100", "Absorbed 0/100"),
        ],
    );
    game.key('a').unwrap();
    assert_eq!(game.mission.world.elapsed_moves(), 0);
    game.replay(&format!(";{hood}")).unwrap();
    let bytes = checkpoint::encode(data, &game).unwrap();
    let copy = checkpoint::decode_with_maps(&bytes, data, maps).unwrap();
    for run in [&game, &copy] {
        prompt(run, false);
        shows(
            run,
            &[("99/100", "99/100"), ("필터 사용 중", "Filter in use")],
        );
        assert_eq!(run.mission.world.tool_charges(hood), Some(99));
        assert!(run.mission.world.gas_mask(hood).unwrap().active);
    }
}

/// Preparing the final charge leaves the cowl active until the next item
/// tick. Reopen the zero-charge checkpoint and wait once to see it expire.
#[test]
fn last_cowl_charge_stays_active_until_the_first_tick() {
    let (data, maps) = populated_catalog();
    let mut game = cowl(1);
    let hood = carried(&game, "helmet_scavenger");
    game.replay(&format!(";{hood}a;{hood}")).unwrap();
    let bytes = checkpoint::encode(data, &game).unwrap();
    let mut copy = checkpoint::decode_with_maps(&bytes, data, maps).unwrap();
    for run in [&mut game, &mut copy] {
        prompt(run, false);
        shows(
            run,
            &[("0/100", "0/100"), ("필터 사용 중", "Filter in use")],
        );
        run.replay(";#").unwrap();
        shows(run, &[("입 15  눈 15", "Mouth 15  Eyes 15")]);
        run.replay("#.#").unwrap();
        shows(run, &[("입 1  눈 1", "Mouth 1  Eyes 1")]);
        run.replay(&format!("#;{hood}")).unwrap();
        prompt(run, false);
        shows(run, &[("0/100", "0/100"), ("필터 소진", "Filter empty")]);
        assert_eq!(run.mission.world.elapsed_moves(), 100);
    }
}

/// At minimum width both values must stay readable without hiding the gas
/// warning or the close key. Activating the worn filter changes both values.
#[test]
fn gas_mask_protection_is_shared_by_weather_and_the_cli() {
    let mut game = outfit(CampaignRules::FungalInfection);
    let worn = carried(&game, "mask_gas");
    for rating in [1, 16] {
        if rating == 16 {
            game.replay(&format!(";{worn}a")).unwrap();
        }
        game.key('#').unwrap();
        screens(&game, |lang, screen| {
            let expected = format!(
                "{} {rating}  {} {rating}",
                lang.text("환경 방호  입", "Protection  Mouth"),
                lang.text("눈", "Eyes"),
            );
            assert!(screen.contains(&expected), "{screen}");
            assert!(
                screen.contains(lang.text("# / Esc 닫기", "# / Esc back")),
                "{screen}"
            );
            let gas = if rating == 16 {
                lang.text("독가스 차단", "Toxic gas blocked")
            } else {
                lang.text("독가스 1", "Toxic gas 1")
            };
            assert!(screen.contains(gas), "{screen}");
        });
        assert_eq!(
            crate::report(&game.mission)["environmental_protection"],
            serde_json::json!({"mouth":rating,"eyes":rating})
        );
        game.key('#').unwrap();
    }
    assert_eq!(game.mission.world.elapsed_moves(), 0);
    let old = outfit(CampaignRules::BookPractice);
    assert!(crate::report(&old.mission)
        .get("environmental_protection")
        .is_none());
}

/// Pack preparation must not equip another mask. Empty filters and old
/// campaigns must not offer a command that cannot be replayed.
#[test]
fn gas_mask_shortcut_requires_an_unprepared_loaded_filter() {
    let mut game = outfit(CampaignRules::FungalInfection);
    let empty = carried(&game, "mask_filter");
    let spare = carried(&game, "mask_gas_xl");
    game.replay(&format!(";{empty}")).unwrap();
    prompt(&game, false);
    shows(&game, &[("필터 소진", "Filter empty")]);
    assert!(game.key('a').is_err());
    game.replay(&format!(";;{spare}")).unwrap();
    prompt(&game, true);
    game.key('A').unwrap();
    shows(
        &game,
        &[("마스크를 착용하세요.", "Wear the mask for protection.")],
    );
    assert_eq!(game.commands(), format!(";{spare}a"));
    assert!(!game.mission.world.instance(spare).unwrap().equipped);
    game.replay(&format!(";{spare}")).unwrap();
    prompt(&game, false);
    shows(&game, &[("착용 시 작동", "Wear to use")]);

    let mut legacy = outfit(CampaignRules::BookPractice);
    let id = carried(&legacy, "mask_gas");
    legacy.replay(&format!(";{id}")).unwrap();
    prompt(&legacy, false);
    assert!(legacy.key('a').is_err());
    assert!(legacy.commands().is_empty());
    assert_eq!(legacy.mission.world.elapsed_moves(), 0);
    assert!(legacy.mission.world.gas_mask(id).is_none());
}

/// Old campaigns never stored preparation or partial absorption. Reject a
/// normalized import that adds either state, even if the mask is inactive.
#[test]
fn gas_mask_state_requires_the_new_campaign_rules() {
    let (data, maps) = populated_catalog();
    for (active, absorbed) in [(true, 0), (false, 75)] {
        let mut raw = survivor();
        let worn = &mut raw["player"]["worn"][1];
        worn["active"] = active.into();
        worn["item_vars"] = serde_json::json!({"gas_absorbed":absorbed.to_string()});
        let save = crt_core::BnSave::parse(&format!("# version 30\n{raw}"), data).unwrap();
        let save = checkpoint::imported_by(save, CampaignRules::BookPractice);
        assert!(save.has_gas_mask_state());
        let start = Start {
            campaign: true,
            campaign_rules: CampaignRules::BookPractice,
            seed: Some(42),
            bn_import: Some(&save),
            ..Default::default()
        };
        assert_eq!(
            start.build(data, Some(maps)).err().unwrap().to_string(),
            "invalid campaign for BN import"
        );
        let current = Start {
            campaign_rules: CampaignRules::FungalInfection,
            ..start
        };
        let game = Session::new(current.build(data, Some(maps)).unwrap());
        let id = carried(&game, "mask_gas");
        let mask = game.mission.world.gas_mask(id).unwrap();
        assert_eq!((mask.active, mask.absorbed), (active, absorbed));
    }
}
