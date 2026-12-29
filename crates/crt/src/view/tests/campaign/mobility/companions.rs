//! Check physical item selection, paid work and cockpit controls through
//! the same checkpoint and keystroke paths as the two interactive clients.
use super::leash::{pen_with, reload};
use super::*;
use crate::{checkpoint, controls::CompanionChoice, mission::CampaignRules};
use serde_json::json;

fn sheep(name: &str, start: Start<'_>) -> Session<'static> {
    pen_with(name, start, |raw| {
        raw["active_monsters"].as_array_mut().unwrap().truncate(1);
        let m = &mut raw["active_monsters"][0];
        m["typeid"] = json!("mon_sheep");
        m["ammo"] = json!({"milk_raw":5});
        raw["player"]["inv"] = json!([{"typeid":"bottle_plastic"},{"typeid":"bottle_plastic"},
            {"typeid":"elec_shears","charges":75}]);
    })
}

fn replay_from(initial: Mission, s: &Session) {
    let mut copy = Session::new(initial);
    copy.replay(s.commands()).unwrap();
    let (data, _) = populated_catalog();
    assert_eq!(
        checkpoint::encode(data, s).unwrap(),
        checkpoint::encode(data, &copy).unwrap()
    );
}

/// Select the second bottle, save before committing, then resume ten
/// seconds into milking. The first bottle must still be empty afterwards.
#[test]
fn milking_resumes_with_the_same_bottle_and_work_tie() {
    let mut s = sheep("milk", Start::default());
    let initial = s.mission.clone();
    s.replay("_6").unwrap();
    shows(&s, &[(", 착유", ", Milk"), ("X 털 깎기", "X Shear")]);
    s.replay(",]").unwrap();
    shows(
        &s,
        &[
            ("착유", "MILKING"),
            ("용기 #3", "Container #3"),
            ("물품 선택", "select item"),
            ("10초 진행", "work 10 s"),
        ],
    );
    assert!(s.commands().is_empty());
    let mut altered = s.mobility.clone();
    altered.companion = Some(CompanionChoice::Milk { vessel: Some(4) });
    assert!(!altered.valid(&s.mission, s.mode));
    let mut s = reload(&s);
    s.key('x').unwrap();
    let job = s.mission.world.animal_work().unwrap();
    assert_eq!(job.vessel, Some(3));
    assert!(job.temporary_tie && job.remaining_moves < job.total_moves);
    assert!(s.mission.world.contents(3).is_none());
    s.key('_').unwrap();
    shows(
        &s,
        &[
            ("N 작업 취소", "N cancel work"),
            ("용기 #3", "Container #3"),
        ],
    );
    let mut s = reload(&s);
    s.key('.').unwrap();
    shows(&s, &[("착유 ×2", "Milk ×2")]);
    assert_eq!(s.commands(), "_6,]x_.");
    assert!(s.mission.world.animal_work().is_none());
    assert!(s.mission.world.contents(2).is_none());
    assert_eq!(s.mission.world.contents(3).unwrap().charges, 2);
    replay_from(initial, &reload(&s));
}

/// Cancel without paying any power. Finishing a fresh job must charge
/// the displayed shears only once and block a second harvest.
#[test]
fn cancelling_shearing_and_finishing_have_different_costs() {
    let mut s = sheep("wool", Start::default());
    let initial = s.mission.clone();
    s.replay("_6x").unwrap();
    shows(
        &s,
        &[
            ("털 깎기", "SHEARING"),
            ("75 → 50", "75 → 50"),
            ("양털 22개", "22 wool staples"),
        ],
    );
    s.replay("x_n").unwrap();
    shows(
        &s,
        &[("동물 작업을 취소했습니다.", "Animal work cancelled.")],
    );
    assert_eq!(s.mission.world.tool_charges(4), Some(75));
    assert!(s.mission.world.animal_work().is_none());
    let mut s = reload(&s);
    s.replay("_6xx_x_.").unwrap();
    shows(&s, &[("양털 ×22", "Wool ×22")]);
    assert_eq!(s.mission.world.tool_charges(4), Some(50));
    replay_from(initial, &reload(&s));
    s.replay("_6x").unwrap();
    shows(&s, &[("털이 자랄 때까지", "Regrowth in")]);
    assert!(s.key('.').is_err());
    assert_eq!(s.mission.world.tool_charges(4), Some(50));
    reload(&s);
}

/// Keep the real cell through installation, an AUTO burst and removal.
/// Save at both selection prompts so the virtual gun never enters a bag.
#[test]
fn powered_cockpit_resumes_aim_and_unloads_the_exact_pack() {
    let mut s = pen_with("mech", Start::default(), |raw| {
        raw["active_monsters"].as_array_mut().unwrap().truncate(1);
        raw["active_monsters"][0]["typeid"] = json!("mon_mech_combat");
        raw["player"]["inv"] = json!([{"typeid":"huge_atomic_battery_cell","charges":149}]);
    });
    let initial = s.mission.clone();
    s.replay("_6").unwrap();
    shows(
        &s,
        &[
            ("배터리 없음", "No battery installed"),
            ("- 배터리", "- battery"),
            ("M 탑승", "M pilot mech"),
        ],
    );
    s.key('-').unwrap();
    shows(
        &s,
        &[("로봇 배터리", "MECH BATTERY"), ("#2   149/", "#2   149/")],
    );
    let mut s = reload(&s);
    s.replay("._6m").unwrap();
    assert_eq!(s.mission.world.mech_charge(), Some(149));
    s.key('_').unwrap();
    shows(
        &s,
        &[
            ("탑승형 로봇", "MECH"),
            ("이동 전력", "Move power"),
            ("D 내리기", "D dismount"),
        ],
    );
    s.replay("_*m6").unwrap();
    let mut s = reload(&s);
    assert_eq!(s.mission.world.mech_fire_mode(), "AUTO");
    s.key('.').unwrap();
    assert_eq!(s.mission.world.mech_charge(), Some(49));
    let mut s = reload(&s);
    s.replay("_4d_6-").unwrap();
    shows(
        &s,
        &[
            ("분리해 발밑에 놓기", "remove to your feet"),
            ("#2   49/", "#2   49/"),
        ],
    );
    let mut s = reload(&s);
    s.key('.').unwrap();
    assert!(s.mission.world.wielded_ranged().is_none());
    assert_eq!(s.mission.world.battery(2).unwrap().charges, 49);
    assert_eq!(
        s.mission.world.instance(2).unwrap().position,
        Some(s.mission.world.player())
    );
    replay_from(initial, &reload(&s));
}

/// A pre-companion campaign must keep its old actions even with current
/// sheep and tool definitions available during replay.
#[test]
fn old_pet_push_campaign_does_not_gain_new_animal_actions() {
    let mut s = sheep(
        "old-stock",
        Start {
            campaign_rules: CampaignRules::NativePetPush,
            ..Start::default()
        },
    );
    s.replay("_6").unwrap();
    for key in [',', 'x', '-'] {
        assert!(s.key(key).is_err());
    }
    let copy = reload(&s);
    assert!(!copy.mission.world.native_companions_enabled());
    screens(&copy, |lang, screen| {
        assert!(!screen.contains(lang.text(", 착유", ", Milk")), "{screen}");
        assert!(
            !screen.contains(lang.text("X 털 깎기", "X Shear")),
            "{screen}"
        );
    });
}

fn loose_milk(name: &str, tied: bool) -> Session<'static> {
    pen_with(name, Start::default(), |raw| {
        raw["active_monsters"].as_array_mut().unwrap().truncate(1);
        let m = &mut raw["active_monsters"][0];
        m["typeid"] = json!("mon_sheep");
        m["ammo"] = json!({"milk_raw":5});
        if tied {
            m["effects"]["tied"] = json!({"12":{"eff_type":"tied","bp":"num_bp","duration":1,"permanent":true,"intensity":1}});
            m["tied_item"] = json!({"typeid":"rope_6"});
        }
        raw["player"]["inv"] = json!([]);
    })
}

/// Save at a non-default direction and quantity. Returning from this
/// prompt restores the highlighted bottle, choosing a pour leaves it empty.
#[test]
fn milk_destination_reloads_and_replays_the_shortest_quantity_path() {
    use crt_core::Direction::{East, South};
    let mut s = sheep("milk-destination", Start::default());
    let initial = s.mission.clone();
    s.replay("_6,]g2]]").unwrap();
    shows(
        &s,
        &[
            ("바닥에 붓기", "POUR ON GROUND"),
            ("동물에 남음 3", "Left on animal 3"),
            ("부을 위치   2", "Destination   2"),
            ("수량 조절", "amount"),
        ],
    );
    let mut s = reload(&s);
    assert_eq!(
        s.mobility.companion,
        Some(CompanionChoice::PourMilk {
            vessel: Some(3),
            direction: Some(South),
            charges: 2,
        })
    );
    for (vessel, charges) in [(Some(3), 0), (Some(3), 6), (Some(4), 2), (None, 2)] {
        let mut invalid = s.mobility.clone();
        invalid.companion = Some(CompanionChoice::PourMilk {
            vessel,
            direction: Some(South),
            charges,
        });
        assert!(!invalid.valid(&s.mission, s.mode));
    }
    assert!(s.commands().is_empty());
    s.key('_').unwrap();
    shows(&s, &[("용기 #3", "Container #3")]);
    s.replay("g2[[[.").unwrap();
    assert_eq!(s.commands(), "_6,g2]].");
    shows(&s, &[("바닥에 부은 양 ×2", "Poured on ground ×2")]);
    let w = &s.mission.world;
    assert!(w.contents(2).is_none() && w.contents(3).is_none());
    assert_eq!(w.livestock(East).unwrap().charges, 3);
    let at = w.player().neighbor(South).unwrap();
    assert_eq!(w.field_at(at, crt_core::FieldKind::Milk), 1);
    assert_eq!(w.field_at(w.player(), crt_core::FieldKind::Milk), 0);
    assert!(!w.instances().any(|it| w.item_id(it.kind) == "milk_raw"));
    replay_from(initial, &reload(&s));
}

/// No container is needed to begin working. Cancel after reaching the
/// liquid prompt, then resume a second job and drink just one fresh portion.
#[test]
fn unbottled_work_keeps_real_tethers_during_cancel_drink_and_pour() {
    use crt_core::Direction::East;
    for tether in [false, true] {
        let mut s = loose_milk(if tether { "milk-tied" } else { "milk-loose" }, tether);
        let initial = s.mission.clone();
        s.replay("_6,").unwrap();
        shows(
            &s,
            &[
                ("E 바로 마시기", "E drink now"),
                ("G 바닥에 붓기", "G pour on ground"),
            ],
        );
        screens(&s, |lang, _| {
            let (context, actions) = lang.actions(&s);
            assert!(
                context
                    && ['e', 'g', '.', 'x']
                        .iter()
                        .all(|k| actions.iter().any(|a| a.0 == *k))
            );
        });
        s.replay("x_.").unwrap();
        assert_eq!(s.mission.world.animal_work().unwrap().remaining_moves, 0);
        shows(&s, &[("짠 젖을 어떻게", "Choose what to do")]);
        let mut s = reload(&s);
        s.replay("_g5]n").unwrap();
        assert_eq!(s.commands(), "_6,x_._n");
        let w = &s.mission.world;
        assert_eq!(w.pet_leash(&w.monsters()[0]).unwrap().tied, tether);
        assert_eq!(w.livestock(East).unwrap().charges, 5);
        s.replay("_6,x_").unwrap();
        let mut s = reload(&s);
        s.key('e').unwrap();
        shows(
            &s,
            &[("갓 짠 젖을 마셨습니다.", "Drank one fresh serving.")],
        );
        assert_eq!(s.mission.world.livestock(East).unwrap().charges, 4);
        s.replay("_6,g.").unwrap();
        shows(&s, &[("바닥에 부은 양 ×4", "Poured on ground ×4")]);
        assert_eq!(
            s.mission
                .world
                .field_at(s.mission.world.player(), crt_core::FieldKind::Milk),
            1
        );
        let w = &s.mission.world;
        assert_eq!(w.livestock(East).unwrap().charges, 0);
        assert_eq!(w.pet_leash(&w.monsters()[0]).unwrap().tied, tether);
        assert!(!w
            .instances()
            .any(|it| w.item_id(it.kind) == "bottle_plastic"));
        replay_from(initial, &reload(&s));
    }
}

/// A selected bottle and a v0.198.0 campaign both disallow changing the
/// destination, even if the new command is injected through a checkpoint.
#[test]
fn committed_bottles_and_legacy_work_refuse_new_destinations() {
    for rules in [
        CampaignRules::NativeCompanions,
        CampaignRules::NativeCompanionActions,
    ] {
        let mut s = sheep(
            if rules == CampaignRules::NativeCompanions {
                "legacy-milk"
            } else {
                "chosen-milk"
            },
            Start {
                campaign_rules: rules,
                ..Start::default()
            },
        );
        s.replay("_6,").unwrap();
        if rules == CampaignRules::NativeCompanionActions {
            s.replay("x_").unwrap();
        }
        let mut s = reload(&s);
        for key in ['e', 'g'] {
            assert!(s.key(key).is_err());
        }
        let mut bad = s.mobility.clone();
        bad.companion = Some(CompanionChoice::PourMilk {
            vessel: Some(2),
            direction: None,
            charges: 5,
        });
        assert!(!bad.valid(&s.mission, s.mode));
        s.key('.').unwrap();
        assert_eq!(reload(&s).mission.world.contents(2).unwrap().charges, 2);
    }
}

/// An imminent automatic charge should show the amount that fits, then
/// disappear on a full pack, including when inspected after a checkpoint.
#[test]
fn cockpit_previews_the_next_real_gain_at_the_global_boundary() {
    let mut s = pen_with("cell-timer", Start::default(), |raw| {
        raw["turn"] = json!(43919);
        raw["active_monsters"].as_array_mut().unwrap().truncate(1);
        let m = &mut raw["active_monsters"][0];
        m["typeid"] = json!("mon_mech_lifter");
        m["battery_item"] = json!({"typeid":"huge_atomic_battery_cell","charges":99961,
            "item_vars":{"last_relic_process":"43200"}});
    });
    let initial = s.mission.clone();
    s.replay("_6").unwrap();
    shows(
        &s,
        &[("다음 자가 충전  +39   1s", "Next recharge  +39   1s")],
    );
    let mut s = reload(&s);
    s.replay("_._6").unwrap();
    shows(&s, &[("100000/100000", "100000/100000")]);
    screens(&s, |lang, screen| {
        assert!(!screen.contains(lang.text("다음 자가 충전", "Next recharge")))
    });
    s.key('_').unwrap();
    replay_from(initial, &reload(&s));
}

fn idle_robot(
    name: &str,
    start: Start<'_>,
    kind: &str,
    items: serde_json::Value,
) -> Session<'static> {
    let kind = kind.to_owned();
    pen_with(name, start, move |raw| {
        raw["active_monsters"] = json!([{"typeid":kind,"pos_abs":[3,2,0],"hp":120}]);
        raw["player"]["inv"] = items;
    })
}

/// The `-` key swipes the industrial card an idle lifter needs. Commit
/// the row after a reload, then insert a battery and board through the
/// same key. The replay must match the live session.
#[test]
fn an_idle_lifter_takes_a_card_then_a_battery_and_a_pilot() {
    let mut s = idle_robot(
        "card",
        Start::default(),
        "mon_mech_lifter",
        json!([{"typeid":"id_industrial"},{"typeid":"huge_atomic_battery_cell","charges":149}]),
    );
    let initial = s.mission.clone();
    s.replay("_6").unwrap();
    shows(&s, &[("- 보안 카드", "- Security card")]);
    s.key('-').unwrap();
    shows(
        &s,
        &[
            ("보안 카드", "SECURITY CARD"),
            ("산업용 ID 카드", "Industrial ID card"),
            ("#2", "#2"),
            ("100 행동력", "100 moves"),
        ],
    );
    assert!(s.commands().is_empty());
    let mut s = reload(&s);
    let before = s.mission.world.elapsed_moves();
    s.key('.').unwrap();
    shows(&s, &[("조종석을 열었습니다", "whirs to life")]);
    assert_eq!(s.commands(), "_6-.");
    assert_eq!(s.mission.world.elapsed_moves() - before, 100);
    assert!(s.mission.world.instance(2).is_none());
    let mut s = reload(&s);
    s.replay("_6").unwrap();
    shows(&s, &[("- 배터리", "- battery"), ("M 탑승", "M pilot mech")]);
    s.replay("-._6m").unwrap();
    assert!(s.mission.world.piloting_mech());
    replay_from(initial, &reload(&s));
}

/// A missing military card is named for the hauler and costs nothing,
/// and the replay stays empty. A hostile lifter and a v0.199.0 campaign
/// offer no card row at all.
#[test]
fn a_missing_card_is_named_while_hostile_and_old_robots_offer_none() {
    let mut s = idle_robot(
        "no-card",
        Start::default(),
        "mon_haulerbot",
        json!([{"typeid":"id_industrial"}]),
    );
    s.replay("_6-").unwrap();
    shows(
        &s,
        &[
            ("군용 ID 카드", "Military ID card"),
            (
                "이 카드를 갖고 있지 않습니다.",
                "You do not carry this card.",
            ),
        ],
    );
    let mut s = reload(&s);
    s.key('.').unwrap();
    shows(
        &s,
        &[("군용 ID 카드가 있어야", "Military ID card required")],
    );
    assert!(s.commands().is_empty());
    assert_eq!(s.mission.world.elapsed_moves(), 0);
    assert!(
        s.mission.world.monsters()[0].attitude(s.mission.world.player())
            != crt_core::MonsterAttitude::Friend
    );
    reload(&s);
    let mut angry = pen_with("angry-card", Start::default(), |raw| {
        raw["active_monsters"] =
            json!([{"typeid":"mon_mech_lifter","pos_abs":[3,2,0],"hp":400,"anger":100}]);
        raw["player"]["inv"] = json!([{"typeid":"id_industrial"}]);
    });
    angry.replay("_6").unwrap();
    no_card_row(&angry);
    assert!(angry.key('-').is_err());
    let mut old = idle_robot(
        "old-card",
        Start {
            campaign_rules: CampaignRules::NativeCompanionActions,
            ..Start::default()
        },
        "mon_mech_lifter",
        json!([{"typeid":"id_industrial"}]),
    );
    old.replay("_6").unwrap();
    no_card_row(&old);
    assert!(old.key('-').is_err());
    assert!(old
        .mission
        .world
        .robot_card(crt_core::Direction::East)
        .is_none());
}

fn no_card_row(s: &Session) {
    screens(s, |lang, screen| {
        assert!(
            !screen.contains(lang.text("보안 카드", "Security card")),
            "{screen}"
        );
    });
}

fn pet_effect() -> serde_json::Value {
    json!({"pet":{"12":{"bp":"num_bp","eff_type":"pet","duration":1,"intensity":1,"permanent":true}}})
}

/// BN's examine has no mounted check before the card branch. Insert a
/// battery, board the lifter, then select the idle cleaner bot east of
/// the cockpit: the panel lists the card, and the swipe keeps the pilot
/// seated. The replay must match the live session.
#[test]
fn a_pilot_swipes_a_card_from_the_cockpit() {
    let mut s = pen_with("cockpit-card", Start::default(), |raw| {
        raw["active_monsters"] = json!([
            {"typeid":"mon_mech_lifter","pos_abs":[3,2,0],"hp":120,"friendly":-1,
                "effects":pet_effect()},
            {"typeid":"mon_hazmatbot","pos_abs":[4,2,0],"hp":20}
        ]);
        raw["player"]["inv"] = json!([{"typeid":"id_industrial"},
            {"typeid":"huge_atomic_battery_cell","charges":149}]);
    });
    let initial = s.mission.clone();
    s.replay("_6-._6m").unwrap();
    assert!(s.mission.world.piloting_mech());
    let mut s = reload(&s);
    s.replay("_6").unwrap();
    shows(
        &s,
        &[
            ("D 내리기", "D dismount"),
            ("- 보안 카드", "- Security card"),
        ],
    );
    s.key('-').unwrap();
    shows(
        &s,
        &[
            ("보안 카드", "SECURITY CARD"),
            ("산업용 ID 카드", "Industrial ID card"),
        ],
    );
    let mut s = reload(&s);
    let before = s.mission.world.elapsed_moves();
    s.key('.').unwrap();
    shows(&s, &[("따라오기 시작", "begins to follow")]);
    assert_eq!(s.mission.world.elapsed_moves() - before, 100);
    assert!(s.mission.world.piloting_mech());
    assert!(s
        .mission
        .world
        .robot_card(crt_core::Direction::East)
        .is_none());
    replay_from(initial, &reload(&s));
}

/// An imported friendly lifter without the `pet` effect is the frame BN
/// sends to the card branch. Its menu row is the card, and neither the
/// battery row nor the pilot key appears until the swipe adds the effect.
#[test]
fn a_friendly_frame_without_the_pet_effect_lists_the_card_not_the_battery() {
    let mut s = pen_with("friendly-frame", Start::default(), |raw| {
        raw["active_monsters"] =
            json!([{"typeid":"mon_mech_lifter","pos_abs":[3,2,0],"hp":120,"friendly":-1}]);
        raw["player"]["inv"] = json!([{"typeid":"id_industrial"},
            {"typeid":"huge_atomic_battery_cell","charges":149}]);
    });
    let initial = s.mission.clone();
    s.replay("_6").unwrap();
    shows(&s, &[("- 보안 카드", "- Security card")]);
    screens(&s, |lang, screen| {
        for (ko, en) in [("- 배터리", "- battery"), ("M 탑승", "M pilot mech")] {
            assert!(!screen.contains(lang.text(ko, en)), "{screen}");
        }
    });
    assert!(s.key('m').is_err());
    let mut s = reload(&s);
    s.replay("-._6").unwrap();
    shows(&s, &[("- 배터리", "- battery"), ("M 탑승", "M pilot mech")]);
    s.key('_').unwrap();
    replay_from(initial, &reload(&s));
}

fn grocery_bot(name: &str, start: Start<'_>, cash: &[u32]) -> Session<'static> {
    let cards: Vec<_> = cash
        .iter()
        .map(|c| json!({"typeid":"cash_card","charges":c}))
        .collect();
    pen_with(name, start, move |raw| {
        raw["active_monsters"] = json!([{"typeid":"mon_grocerybot","pos_abs":[3,2,0],"hp":80}]);
        raw["player"]["inv"] = json!(cards);
    })
}

/// The `-` key opens BN's friendship menu on a grocery bot. Type minutes,
/// reload with the partial amount, erase a digit and pay: no time passes
/// and the replay holds the digits. Paying the prefilled maximum records
/// its digits too, so the replay never depends on the prefill.
#[test]
fn a_grocery_bot_sells_typed_minutes_and_replays_the_amount() {
    let mut s = grocery_bot("pay", Start::default(), &[1234]);
    let initial = s.mission.clone();
    s.replay("_6").unwrap();
    shows(&s, &[("- 친선 관계", "- Friendship")]);
    s.key('-').unwrap();
    shows(
        &s,
        &[
            ("친선 관계", "FRIENDSHIP"),
            ("$12.34", "$12.34"),
            ("123분", "123 min"),
            ("0–9 분 입력", "0–9 minutes"),
            (". / Enter 결제", ". / Enter pay"),
        ],
    );
    shows(&s, &[("현재 친선   없음", "Friendship lasts   none")]);
    s.replay("75").unwrap();
    let mut s = reload(&s);
    assert_eq!(
        s.mobility.companion,
        Some(CompanionChoice::Pay { minutes: Some(75) })
    );
    s.key('\u{8}').unwrap();
    shows(&s, &[("구매   7분   $0.70", "Buy   7 min   $0.70")]);
    s.key('.').unwrap();
    shows(&s, &[("7분 동안 따라옵니다.", "follows you for 7 min.")]);
    assert_eq!(s.commands(), "_6-7.");
    assert_eq!(s.mission.world.elapsed_moves(), 0);
    let mut s = reload(&s);
    s.replay("_6-").unwrap();
    shows(
        &s,
        &[
            ("$11.64", "$11.64"),
            ("현재 친선   7분", "Friendship lasts   7 min"),
        ],
    );
    s.key('.').unwrap();
    assert_eq!(s.commands(), "_6-7._6-116.");
    shows(&s, &[("2시간 3분", "2 h 3 min")]);
    let w = &s.mission.world;
    assert_eq!(w.bot_payment(crt_core::Direction::East).unwrap().cents, 4);
    replay_from(initial, &reload(&s));
}

/// Without cash BN offers only to quit, and an amount of zero cancels in
/// silence. Neither records a command or spends time. A v0.199.0
/// campaign offers no friendship menu.
#[test]
fn no_cash_and_zero_minutes_record_nothing_and_old_campaigns_refuse() {
    let mut s = grocery_bot("broke", Start::default(), &[]);
    s.replay("_6-").unwrap();
    shows(
        &s,
        &[(
            "지금은 친선 관계를 연장할 수 없습니다.",
            "You cannot extend the friendship now.",
        )],
    );
    let mut s = reload(&s);
    s.key('.').unwrap();
    shows(&s, &[("연장할 수 없습니다", "cannot extend")]);
    assert!(s.commands().is_empty());
    let mut s = grocery_bot("zero", Start::default(), &[500]);
    s.replay("_6-0").unwrap();
    shows(&s, &[("구매   0분   $0.00", "Buy   0 min   $0.00")]);
    s.key('.').unwrap();
    assert!(s.commands().is_empty());
    assert!(!s.mission.world.monsters()[0].bn_friendly());
    reload(&s);
    let mut old = grocery_bot(
        "old-pay",
        Start {
            campaign_rules: CampaignRules::NativeCompanionActions,
            ..Start::default()
        },
        &[500],
    );
    old.replay("_6").unwrap();
    assert!(old.key('-').is_err());
}

fn deployed_turret(name: &str, start: Start<'_>) -> Session<'static> {
    pen_with(name, start, |raw| {
        raw["active_monsters"] = json!([{"typeid":"mon_turret_light","pos_abs":[3,2,0],"hp":5,
            "friendly":-1,"ammo":{"9mmfmj":90}}]);
    })
}

/// The `-` key offers deactivation for a friendly turret. The panel names
/// the revert item, the ammo and the cost at both terminal sizes. Commit
/// after a reload: the turret becomes its item, 100 moves pass, and the
/// replay records `-` and `.` and matches the live session.
#[test]
fn a_friendly_turret_deactivates_into_its_item_and_replays() {
    let mut s = deployed_turret("turret-off", Start::default());
    let initial = s.mission.clone();
    s.replay("_6").unwrap();
    shows(&s, &[("- 끄기", "- Turn off")]);
    s.key('-').unwrap();
    shows(
        &s,
        &[
            ("로봇 끄기", "DEACTIVATE"),
            ("로봇 자리에", "On its square"),
            ("탄약", "Ammo"),
            ("×90", "×90"),
            ("100 행동력", "100 moves"),
        ],
    );
    assert!(s.commands().is_empty());
    let mut s = reload(&s);
    let before = s.mission.world.elapsed_moves();
    s.key('.').unwrap();
    shows(&s, &[("로봇을 껐습니다", "Robot deactivated")]);
    assert_eq!(s.commands(), "_6-.");
    assert_eq!(s.mission.world.elapsed_moves() - before, 100);
    assert!(s.mission.world.monsters().is_empty());
    replay_from(initial, &reload(&s));
}

/// BN's item::tname shows an inactive robot's name in place of its type.
/// A named turret turns off into an item that keeps the name. The nearby
/// list shows it, and once it is picked up so do the inventory and the
/// carried list, in both languages and at both terminal sizes. The
/// 60-column Hangul name shows whole where it fits and is cut with …
/// where it does not, as the fit counts double-width glyphs.
#[test]
fn a_named_turret_item_shows_its_name_in_every_item_list() {
    let name = "볼트".repeat(15);
    let label = name.clone();
    let mut s = pen_with("turret-named", Start::default(), move |raw| {
        raw["active_monsters"] = json!([{"typeid":"mon_turret_light","pos_abs":[3,2,0],"hp":5,
            "friendly":-1,"ammo":{"9mmfmj":90},"unique_name":label}]);
    });
    s.replay("_6-.").unwrap();
    let w = &s.mission.world;
    let id = w
        .instances()
        .find(|it| w.item_id(it.kind) == "bot_turret_light")
        .unwrap()
        .id;
    let state = w.robot_item(id).unwrap();
    assert_eq!(state.label.as_deref(), Some(name.as_str()));
    let named = |s: &Session| {
        screens(s, |_, screen| {
            let row = screen
                .lines()
                .find(|row| row.contains("볼트볼트볼트"))
                .unwrap_or_else(|| panic!("{screen}"));
            assert!(row.contains(&name) != row.contains('…'), "{screen}");
        });
    };
    s.replay(&format!(",{id}")).unwrap();
    named(&s);
    s.key('.').unwrap();
    assert_eq!(s.mission.world.instance(id).unwrap().position, None);
    s.key('i').unwrap();
    named(&s);
    s.key(';').unwrap();
    named(&s);
}

/// A pet mech lists its battery first and deactivation second. Step to
/// the second row with `]`, commit, and find the battery at your feet.
/// A v0.199.0 campaign offers no deactivation for the same turret.
#[test]
fn a_pet_mech_lists_deactivation_after_its_battery() {
    let mut s = idle_robot(
        "mech-off",
        Start::default(),
        "mon_mech_lifter",
        json!([{"typeid":"id_industrial"},{"typeid":"huge_atomic_battery_cell","charges":149}]),
    );
    let initial = s.mission.clone();
    s.replay("_6-._6-.").unwrap();
    s.replay("_6").unwrap();
    shows(&s, &[("배터리 장착·분리·로봇 끄기", "battery, deactivate")]);
    s.key('-').unwrap();
    assert!(matches!(
        s.mobility.companion,
        Some(CompanionChoice::Battery { .. })
    ));
    s.key(']').unwrap();
    assert_eq!(s.mobility.companion, Some(CompanionChoice::Deactivate));
    shows(
        &s,
        &[("배터리 → 발밑", "Battery → your feet"), ("2/2", "2/2")],
    );
    let mut s = reload(&s);
    s.key('.').unwrap();
    assert_eq!(s.commands(), "_6-._6-._6-].");
    let w = &s.mission.world;
    assert!(w.monsters().is_empty());
    let cell = w
        .instances()
        .find(|it| w.item_id(it.kind) == "huge_atomic_battery_cell")
        .unwrap();
    assert_eq!(cell.position, Some(w.player()));
    replay_from(initial, &reload(&s));
    let mut old = deployed_turret(
        "old-off",
        Start {
            campaign_rules: CampaignRules::NativeCompanionActions,
            ..Start::default()
        },
    );
    old.replay("_6").unwrap();
    assert!(old.key('-').is_err());
}

/// A pet robot with every kind of gear lists each destination in BN's
/// order, and the longest panel still fits both terminal sizes. Only a
/// PET_MOUNTABLE robot such as the hauler can wear tack, so this hauler
/// carries a bag with contents, armor, a leash and a saddle.
#[test]
fn a_fully_equipped_pet_robot_lists_every_destination() {
    let effect = |id: &str| json!({"12":{"bp":"num_bp","eff_type":id,"duration":1,"intensity":1}});
    let mut s = pen_with("gear-off", Start::default(), |raw| {
        raw["active_monsters"] = json!([{"typeid":"mon_haulerbot","pos_abs":[3,2,0],"hp":5,
            "friendly":-1,"effects":{"pet":effect("pet"),"leashed":effect("leashed"),
                "monster_saddled":effect("monster_saddled")},
            "storage_item":{"typeid":"backpack"},"inv":[{"typeid":"rock"}],
            "armor_item":{"typeid":"jacket_leather"},"tied_item":{"typeid":"rope_6"},
            "tack_item":{"typeid":"horse_tack"}}]);
    });
    s.replay("_6-").unwrap();
    shows(
        &s,
        &[
            ("가방 내용물 → 발밑", "Bag contents → your feet"),
            ("가방 → 발밑", "Bag → your feet"),
            ("갑옷 → 로봇 자리", "Armor → its square"),
            ("목줄 → 소지품", "Leash → inventory"),
            ("마구 → 소지품", "Tack → inventory"),
            ("700 행동력", "700 moves"),
        ],
    );
    s.key('.').unwrap();
    assert_eq!(s.commands(), "_6-.");
    let w = &s.mission.world;
    assert!(w.monsters().is_empty());
    let tack = w
        .instances()
        .find(|it| w.item_id(it.kind) == "horse_tack")
        .unwrap();
    assert_eq!(tack.position, None);
}

/// A military dispatch drops five kinds of hack drones. Each one gets its
/// own row, so the 52-column panel at 56×21 cuts none of them, and the
/// commit row with the cost and the key hints for all seven rows still
/// show below the list in both languages.
#[test]
fn every_dropped_ammo_kind_has_its_own_row() {
    let mut s = pen_with("dispatch-off", Start::default(), |raw| {
        raw["active_monsters"] = json!([{"typeid":"mon_dispatch_military","pos_abs":[3,2,0],
            "hp":5,"friendly":-1,"ammo":{"bot_c4_hack":10,"bot_flashbang_hack":10,
            "bot_gasbomb_hack":10,"bot_grenade_hack":20,"bot_mininuke_hack":1}}]);
    });
    s.replay("_6-").unwrap();
    shows(
        &s,
        &[
            ("inactive military dispatch", "inactive military dispatch"),
            ("inactive C-4 hack ×10", "inactive C-4 hack ×10"),
            ("inactive flashbang hack ×10", "inactive flashbang hack ×10"),
            ("inactive tear gas hack ×10", "inactive tear gas hack ×10"),
            ("inactive grenade hack ×20", "inactive grenade hack ×20"),
            ("inactive mininuke hack ×1", "inactive mininuke hack ×1"),
            (
                ". / Enter 끄기   100 행동력",
                ". / Enter deactivate   100 moves",
            ),
            ("[ ] 물품 선택   1/7", "[ ] select item   1/7"),
            ("Esc 뒤로", "Esc back"),
        ],
    );
}

/// A friendly light turret with 40 of 90 rounds, beside a survivor who
/// carries 80 loose 9x19mm FMJ rounds.
fn half_turret(name: &str, start: Start<'_>) -> Session<'static> {
    pen_with(name, start, |raw| {
        raw["active_monsters"] = json!([{"typeid":"mon_turret_light","pos_abs":[3,2,0],"hp":5,
            "friendly":-1,"ammo":{"9mmfmj":40}}]);
        raw["player"]["inv"] = json!([{"typeid":"9mmfmj","charges":80}]);
    })
}

/// BN #9909 adds reload and unload to the friendly robot menu. CRT lists
/// them after deactivation, so `_6-.` still turns the turret off. Step
/// with `]` to the reload row, check both languages at both sizes, save,
/// and commit: 50 rounds load for 100 moves and the replay records
/// `_6-].`. `x` on the reload row changes nothing. The unload row follows
/// reload, and a full turret's reload row only says why, records nothing
/// and spends no time.
#[test]
fn a_turret_lists_reload_and_unload_after_deactivation() {
    let mut s = half_turret("turret-reload", Start::default());
    let initial = s.mission.clone();
    s.replay("_6-").unwrap();
    assert_eq!(s.mobility.companion, Some(CompanionChoice::Deactivate));
    s.key(']').unwrap();
    assert_eq!(
        s.mobility.companion,
        Some(CompanionChoice::Reload { pick: Some((0, 0)) })
    );
    shows(
        &s,
        &[
            ("재장전", "RELOAD"),
            ("9x19mm FMJ 40/90", "9x19mm FMJ 40/90"),
            ("휴대   9x19mm FMJ ×80", "Carried   9x19mm FMJ ×80"),
            ("장전량   50", "Loads   50"),
            (
                ". / Enter 장전   100 행동력",
                ". / Enter reload   100 moves",
            ),
            ("2/3", "2/3"),
        ],
    );
    // Only `.` or `y` commits. Another key changes nothing.
    let (data, _) = populated_catalog();
    let saved = checkpoint::encode(data, &s).unwrap();
    assert!(s.key('x').is_err());
    assert_eq!(checkpoint::encode(data, &s).unwrap(), saved);
    assert!(s.commands().is_empty());
    s.key(']').unwrap();
    assert_eq!(
        s.mobility.companion,
        Some(CompanionChoice::Unload { pick: (0, 0) })
    );
    shows(
        &s,
        &[
            ("탄약 빼기", "UNLOAD"),
            ("9x19mm FMJ ×40 → 소지품", "9x19mm FMJ ×40 → inventory"),
            (
                ". / Enter 탄약 빼기   100 행동력",
                ". / Enter unload   100 moves",
            ),
        ],
    );
    s.key('[').unwrap();
    let mut s = reload(&s);
    let before = s.mission.world.elapsed_moves();
    s.key('.').unwrap();
    shows(&s, &[("장전: 9x19mm FMJ ×50", "Reloaded: 9x19mm FMJ ×50")]);
    assert_eq!(s.commands(), "_6-].");
    assert_eq!(s.mission.world.elapsed_moves() - before, 100);
    replay_from(initial.clone(), &reload(&s));

    s.replay("_6-]").unwrap();
    assert_eq!(
        s.mobility.companion,
        Some(CompanionChoice::Reload { pick: None })
    );
    shows(
        &s,
        &[(
            "무기가 이미 가득 찼습니다.",
            "The weapons are already fully loaded.",
        )],
    );
    let before = s.mission.world.elapsed_moves();
    s.key('.').unwrap();
    shows(
        &s,
        &[(
            "로봇의 무기가 이미 가득 찼습니다.",
            "The robot's weapons are already fully loaded.",
        )],
    );
    assert_eq!(s.commands(), "_6-].");
    assert_eq!(s.mission.world.elapsed_moves(), before);

    let mut off = Session::new(initial);
    off.replay("_6-.").unwrap();
    assert!(off.mission.world.monsters().is_empty());
}

/// Unload from a saved selection, which must name a row the menu shows:
/// all 40 rounds go to the inventory for
/// 100 moves. The replay records the shorter path back, `_6-[.`, as for
/// every other cursor. A v0.200.0 campaign keeps
/// a single deactivation row, so `]` stays on it.
#[test]
fn a_turret_unloads_after_a_save_and_old_campaigns_have_no_rows() {
    let mut s = half_turret("turret-unload", Start::default());
    let initial = s.mission.clone();
    s.replay("_6-]]").unwrap();
    let mut s = reload(&s);
    assert_eq!(
        s.mobility.companion,
        Some(CompanionChoice::Unload { pick: (0, 0) })
    );
    // A checkpoint can only name a row the menu shows now.
    for row in [
        CompanionChoice::Unload { pick: (0, 1) },
        CompanionChoice::Unload { pick: (1, 0) },
        CompanionChoice::Reload { pick: None },
        CompanionChoice::Reload { pick: Some((0, 1)) },
    ] {
        let mut invalid = s.mobility.clone();
        invalid.companion = Some(row);
        assert!(!invalid.valid(&s.mission, s.mode), "{row:?}");
    }
    s.key('.').unwrap();
    shows(
        &s,
        &[("탄약 회수: 9x19mm FMJ ×40", "Unloaded: 9x19mm FMJ ×40")],
    );
    assert_eq!(s.commands(), "_6-[.");
    let w = &s.mission.world;
    assert!(w.robot_ammo(&w.monsters()[0]).is_empty());
    replay_from(initial, &reload(&s));

    let mut old = half_turret(
        "turret-old",
        Start {
            campaign_rules: CampaignRules::NativeRobotControls,
            ..Start::default()
        },
    );
    old.replay("_6-]").unwrap();
    assert_eq!(old.mobility.companion, Some(CompanionChoice::Deactivate));
    assert!(old.mission.world.robot_reload(Direction::East).is_none());
}

/// A military dispatch lists five slots of whole hack drones, the
/// tallest reload panel. Each slot keeps its own `name n/max` row, and the
/// carried line, the amount, the commit row with the cost and the key
/// hints still fit 56×21 in both languages. Reload takes the two missing
/// drones, and the replay matches the live session.
#[test]
fn a_dispatch_reload_panel_fits_every_slot() {
    let mut s = pen_with("dispatch-reload", Start::default(), |raw| {
        raw["active_monsters"] = json!([{"typeid":"mon_dispatch_military","pos_abs":[3,2,0],
            "hp":5,"friendly":-1,"ammo":{"bot_c4_hack":10,"bot_flashbang_hack":10,
            "bot_gasbomb_hack":10,"bot_grenade_hack":18,"bot_mininuke_hack":1}}]);
        raw["player"]["inv"] = json!([{"typeid":"bot_grenade_hack"},
            {"typeid":"bot_grenade_hack"},{"typeid":"bot_grenade_hack"}]);
    });
    let initial = s.mission.clone();
    s.replay("_6-]").unwrap();
    assert_eq!(
        s.mobility.companion,
        Some(CompanionChoice::Reload { pick: Some((3, 0)) })
    );
    shows(
        &s,
        &[
            ("inactive C-4 hack 10/10", "inactive C-4 hack 10/10"),
            (
                "inactive flashbang hack 10/10",
                "inactive flashbang hack 10/10",
            ),
            (
                "inactive tear gas hack 10/10",
                "inactive tear gas hack 10/10",
            ),
            ("inactive grenade hack 18/20", "inactive grenade hack 18/20"),
            ("inactive mininuke hack 1/1", "inactive mininuke hack 1/1"),
            (
                "휴대   inactive grenade hack ×3",
                "Carried   inactive grenade hack ×3",
            ),
            ("장전량   2", "Loads   2"),
            (
                ". / Enter 장전   100 행동력",
                ". / Enter reload   100 moves",
            ),
            ("[ ] 물품 선택   2/7", "[ ] select item   2/7"),
            ("Esc 뒤로", "Esc back"),
        ],
    );
    s.key('.').unwrap();
    assert_eq!(s.commands(), "_6-].");
    shows(
        &s,
        &[(
            "장전: inactive grenade hack ×2",
            "Reloaded: inactive grenade hack ×2",
        )],
    );
    replay_from(initial, &reload(&s));
}

/// The same turret with no rounds on the survivor. Its reload row says
/// that compatible ammo is missing, not that the weapons are full, and
/// keeps that row through a checkpoint. Confirming shows BN's notice,
/// records nothing and spends no time.
#[test]
fn a_reload_without_rounds_names_the_missing_ammo() {
    let mut s = pen_with("turret-dry", Start::default(), |raw| {
        raw["active_monsters"] = json!([{"typeid":"mon_turret_light","pos_abs":[3,2,0],"hp":5,
            "friendly":-1,"ammo":{"9mmfmj":40}}]);
        raw["player"]["inv"] = json!([]);
    });
    s.replay("_6-]").unwrap();
    let mut s = reload(&s);
    assert_eq!(
        s.mobility.companion,
        Some(CompanionChoice::Reload { pick: None })
    );
    shows(
        &s,
        &[
            ("재장전", "RELOAD"),
            ("9x19mm FMJ 40/90", "9x19mm FMJ 40/90"),
            ("호환 탄약이 없습니다.", "You need compatible ammo."),
            ("[ ] 물품 선택   2/3", "[ ] select item   2/3"),
        ],
    );
    let before = s.mission.world.elapsed_moves();
    s.key('.').unwrap();
    shows(
        &s,
        &[(
            "장전할 호환 탄약이 없습니다.",
            "You don't have compatible ammo to reload it.",
        )],
    );
    assert!(s.commands().is_empty());
    assert_eq!(s.mission.world.elapsed_moves(), before);
}

/// A turret that a BN mission tracks cannot be deactivated, but BN still
/// lists reload for it. The movement panel then names the reload under
/// `-`, `-` opens on the reload row, the row survives a checkpoint, and
/// `.` loads the missing rounds. The replay records `_6-.`.
#[test]
fn a_mission_turret_names_reload_under_the_robot_key() {
    let mut s = pen_with("turret-mission", Start::default(), |raw| {
        raw["active_monsters"] = json!([{"typeid":"mon_turret_light","pos_abs":[3,2,0],"hp":5,
            "friendly":-1,"ammo":{"9mmfmj":40},"mission_id":7}]);
        raw["player"]["inv"] = json!([{"typeid":"9mmfmj","charges":80}]);
    });
    let initial = s.mission.clone();
    s.replay("_6").unwrap();
    shows(&s, &[("- 재장전", "- Reload")]);
    s.key('-').unwrap();
    assert_eq!(
        s.mobility.companion,
        Some(CompanionChoice::Reload { pick: Some((0, 0)) })
    );
    shows(&s, &[("[ ] 물품 선택   1/2", "[ ] select item   1/2")]);
    let mut s = reload(&s);
    assert_eq!(
        s.mobility.companion,
        Some(CompanionChoice::Reload { pick: Some((0, 0)) })
    );
    s.key('.').unwrap();
    assert_eq!(s.commands(), "_6-.");
    let w = &s.mission.world;
    let loaded: Vec<_> = w.robot_ammo(&w.monsters()[0]).into_iter().collect();
    assert_eq!(loaded, [("9mmfmj".to_owned(), 90)]);
    replay_from(initial, &reload(&s));
}

/// Select the damaged turret on the floor by its BN id. A saved direction
/// prompt must still refer to that copy. The canonical replay needs only
/// its number and the two keys, even when the user filtered the list.
#[test]
fn robot_deployment_resumes_at_the_direction_prompt() {
    let mut s = pen_with("turret-place", Start::default(), |raw| {
        raw["active_monsters"] = json!([{"typeid":"mon_turret_light","pos_abs":[3,2,0],
            "hp":15,"friendly":-1,"ammo":{"9mmfmj":90}}]);
        raw["player"]["skills"] = json!({"electronics":6,"computer":6});
        raw["player"]["inv"] = json!([{"typeid":"9mmfmj","charges":80}]);
    });
    let initial = s.mission.clone();
    s.replay("_6-").unwrap();
    shows(&s, &[("다시 배치", "To redeploy")]);
    s.replay(".,/bot_turret_light.").unwrap();
    shows(
        &s,
        &[
            ("A 로봇 배치", "A deploy robot"),
            ("HP 14", "HP 14"),
            ("우호", "friendly"),
        ],
    );
    screens(&s, |lang, _| {
        assert!(lang
            .actions(&s)
            .1
            .contains(&('a', lang.text("로봇 배치", "Deploy robot"))));
    });
    s.key('a').unwrap();
    let id = s.menu.id.unwrap();
    assert!(s.menu.deploying);
    assert_eq!(s.commands(), "_6-.");
    let mut s = reload(&s);
    shows(
        &s,
        &[
            ("로봇을 놓을 방향", "Deploy where?"),
            ("방향키", "arrows"),
            ("100행동점", "100 moves"),
        ],
    );
    let before = s.mission.world.elapsed_moves();
    assert!(s.key('.').is_err());
    assert!(s.menu.deploying);
    s.key(',').unwrap();
    assert_eq!(s.mission.world.elapsed_moves(), before);
    assert!(s.mission.world.instance(id).is_some());
    s.replay(&format!(",{id}a")).unwrap();
    let mut s = reload(&s);
    s.key('d').unwrap();
    shows(
        &s,
        &[
            ("우호 로봇을 배치했습니다", "Friendly robot deployed"),
            ("HP 14", "HP 14"),
        ],
    );
    assert_eq!(s.commands(), format!("_6-.,{id}a6"));
    let world = &s.mission.world;
    assert!(world.instance(id).is_none());
    assert_eq!(world.elapsed_moves() - before, 100);
    assert_eq!(world.robot_ammo(&world.monsters()[0])["9mmfmj"], 80);
    replay_from(initial, &reload(&s));
}

/// A nearby pet can block a manual deployment without taking ammo or a
/// turn. A carried drone deploys immediately. Selecting the forced hostile
/// turret again on a free tile consumes it and displays a warning.
#[test]
fn robot_deployment_handles_occupied_squares_and_automatic_drones() {
    let mut s = pen_with("carried-bots", Start::default(), |raw| {
        raw["active_monsters"].as_array_mut().unwrap().truncate(1);
        raw["player"]["worn"] = json!([{"typeid":"backpack_hiking"}]);
        raw["player"]["inv"] = json!([
            {"typeid":"bot_turret_light","item_tags":["SPAWN_HOSTILE"]},
            {"typeid":"bot_grenade_hack","item_tags":["SPAWN_FRIENDLY"]}
        ]);
    });
    let initial = s.mission.clone();
    s.replay(";/bot_turret_light.").unwrap();
    shows(&s, &[("적대", "hostile")]);
    s.replay("a6").unwrap();
    shows(&s, &[("로봇을 놓을 빈칸이 없습니다", "No free square")]);
    assert_eq!(s.mission.world.elapsed_moves(), 0);
    assert!(s.commands().is_empty());
    s.replay(";/bot_grenade_hack.").unwrap();
    shows(
        &s,
        &[("A 자동 배치", "A auto-deploy"), ("60행동점", "60 moves")],
    );
    let before = s.mission.world.elapsed_cost(60);
    s.key('a').unwrap();
    assert_eq!(s.mode, crate::controls::Mode::Move);
    assert_eq!(s.mission.world.elapsed_moves(), u64::from(before));
    let mut s = reload(&s);
    let w = &s.mission.world;
    let key = [Direction::South, Direction::West, Direction::North]
        .into_iter()
        .find(|&d| {
            !w.monsters()
                .iter()
                .any(|m| Some(m.position) == w.player().neighbor(d))
        })
        .unwrap();
    s.replay(&format!(
        ";/bot_turret_light.a{}",
        crate::controls::step_key(key)
    ))
    .unwrap();
    shows(&s, &[("적대로 깨어났습니다", "turned hostile")]);
    replay_from(initial, &reload(&s));
}

/// v0.200.0 keeps the old deactivation-only menu, even after upgrading
/// the checkpoint. A forged direction selection must also be refused.
#[test]
fn robot_deployment_is_unavailable_in_a_robot_controls_campaign() {
    let mut old = deployed_turret(
        "turret-old-place",
        Start {
            campaign_rules: CampaignRules::NativeRobotControls,
            ..Start::default()
        },
    );
    old.replay("_6-").unwrap();
    shows(
        &old,
        &[("다시 배치할 수 없습니다", "cannot deploy it again")],
    );
    old.replay(".,/bot_turret_light.").unwrap();
    let mut old = reload(&old);
    assert!(old.key('a').is_err());
    let id = old.menu.rows(&old.mission.world, old.mode)[0].id;
    old.menu.id = Some(id);
    old.menu.deploying = true;
    assert!(!old.menu.valid_source(&old.mission.world, old.mode));
    let (data, maps) = populated_catalog();
    let bytes = checkpoint::encode(data, &old).unwrap();
    assert!(checkpoint::decode_with_maps(&bytes, data, maps).is_err());
}

/// Re-encode each invalid direction prompt with a valid checksum, so the
/// loader must catch a changed physical item, filter, list or subcommand.
#[test]
fn robot_deployment_rejects_inconsistent_menu_state() {
    let mut s = deployed_turret("turret-menu", Start::default());
    s.replay("_6-.,/bot_turret_light.a").unwrap();
    let (data, maps) = populated_catalog();
    let ammo = s
        .mission
        .world
        .instances()
        .find(|it| s.mission.world.item_id(it.kind) == "9mmfmj")
        .unwrap()
        .id;
    let original = s.menu.clone();
    for change in 0..8 {
        s.menu = original.clone();
        match change {
            0 => s.menu.count = Some(1),
            1 => s.menu.aiming = true,
            2 => s.menu.filter = "hammer".into(),
            3 => s.menu.id = None,
            4 => s.menu.id = Some(ammo),
            5 => s.menu.editing = true,
            6 => s.menu.pour_from = Some(ammo),
            _ => s.mode = crate::controls::Mode::Carried,
        }
        let bytes = checkpoint::encode(data, &s).unwrap();
        assert!(
            checkpoint::decode_with_maps(&bytes, data, maps).is_err(),
            "{change}"
        );
    }
}

/// Keeping a warning on screen gives the player time to step behind cover.
/// Save while aimed at, then inspect the spent cartridge on both clients.
#[test]
fn an_enemy_gun_warns_before_firing_and_identifies_the_last_round() {
    let mut s = pen_with("hostile-gun", Start::default(), |raw| {
        raw["player"]["worn"] = json!([]);
        raw["active_monsters"] = json!([{
            "typeid":"mon_turret_light", "pos_abs":[3,2,0], "hp":30, "ammo":{"9mmfmj":1}
        }]);
    });
    let initial = s.mission.clone();
    let warning = ("적이 조준 중! 엄폐하세요", "Enemy aiming! Take cover");
    let quiet = |s: &Session| {
        screens(s, |lang, screen| {
            assert!(
                !screen.contains(lang.text(warning.0, warning.1)),
                "{screen}"
            );
        })
    };
    quiet(&s);
    s.key('.').unwrap();
    shows(&s, &[warning]);
    let mut s = reload(&s);
    shows(&s, &[warning]);
    s.key('.').unwrap();
    shows(&s, &[warning]);
    s.key('.').unwrap();
    quiet(&s);
    assert_eq!(s.mission.world.combat_report().unwrap().attacks.len(), 1);
    s.key('?').unwrap();
    let mut s = reload(&s);
    shows(
        &s,
        &[
            ("총기", "Gun"),
            ("ksub2000_turret_fake", "ksub2000_turret_fake"),
            ("9mmfmj", "9mmfmj"),
            ("투사체 경로", "Shot path"),
        ],
    );
    s.key('?').unwrap();
    s.key('.').unwrap();
    quiet(&s);
    replay_from(initial, &s);
}

/// A saved v0.201 world never enables shooting, even if the turret has
/// ammunition and a line of sight when reopened by a newer executable.
#[test]
fn a_robot_item_campaign_keeps_the_hostile_turret_inert() {
    let mut s = pen_with(
        "old-gun",
        Start {
            campaign_rules: CampaignRules::NativeRobotItems,
            ..Start::default()
        },
        |raw| {
            raw["active_monsters"] = json!([{
                "typeid":"mon_turret_light", "pos_abs":[3,2,0], "hp":30, "ammo":{"9mmfmj":1}
            }]);
        },
    );
    s.key('.').unwrap();
    let mut s = reload(&s);
    s.replay("...").unwrap();
    let world = &s.mission.world;
    assert!(!world.monster_guns_enabled());
    assert!(world.gun_aiming_at_survivor().is_none());
    assert!(world.combat_report().is_none());
    assert_eq!(world.robot_ammo(&world.monsters()[0])["9mmfmj"], 1);
    reload(&s);
}

/// Open the item list, save the throw cursor and resume the fuse. The
/// pulse type and countdown must fit both map widths in both languages.
#[test]
fn electronic_throw_resumes_the_same_fuse_and_temporary_side() {
    for (id, name, effect) in [
        (
            "scrambler",
            ("스크램블러", "Scrambler"),
            ("로봇 일시 우호", "Temporary robot ally"),
        ),
        ("grenade_emp", ("EMP", "EMP"), ("로봇 피해", "Robot damage")),
    ] {
        let mut s = pen_with(id, Start::default(), |raw| {
            raw["player"]["worn"] = json!([{"typeid":"jacket_leather"}]);
            raw["player"]["inv"] = json!([{"typeid":id}]);
            raw["active_monsters"] = json!([{
                "typeid":"mon_turret_light", "pos_abs":[3,2,0], "hp":15, "ammo":{"9mmfmj":17},
                "special_attacks":{"gun":{"enabled":false,"cooldown":0}}
            }]);
        });
        let initial = s.mission.clone();
        s.replay(";2").unwrap();
        shows(&s, &[name, ("신관 3s", "Fuse 3s"), ("반경 4", "Radius 4")]);
        s.replay("@7").unwrap();
        shows(&s, &[("아직 켜지 않았습니다.", "It is not armed yet.")]);
        s.cancel();
        arm(&mut s, id);
        s.replay(";2@7").unwrap();
        shows(&s, &[effect, ("신관 4s", "Fuse 4s")]);
        let mut s = reload(&s);
        assert_eq!(s.aim.unwrap().thrown, Some(2));
        assert_eq!(s.mission.world.elapsed_moves(), 0);
        s.key('.').unwrap();
        let bomb = &s.mission.world.active_explosives()[0];
        assert_eq!(bomb.detonate_at, 400);
        shows(&s, &[name, ("반경 4", "Radius 4")]);
        let mut s = reload(&s);
        while s.mission.world.elapsed_moves() < 400 {
            s.key('.').unwrap();
        }
        assert!(s.mission.world.active_explosives().is_empty());
        if id == "scrambler" {
            shows(&s, &[("임시 우호", "Temporary ally")]);
            let w = &s.mission.world;
            assert!(w.temporary_friendship_moves(&w.monsters()[0]).is_some());
            assert!(!w.monsters()[0].bn_friendly());
        }
        let restored = reload(&s);
        replay_from(initial, &restored);
    }
}

/// A positive BN flag is a countdown, not a pet. Resume one second
/// before expiry and let the map replace it with a new aiming warning.
#[test]
fn temporary_ally_countdown_yields_to_a_real_threat() {
    let mut s = pen_with("temporary-gun", Start::default(), |raw| {
        raw["active_monsters"] = json!([{
            "typeid":"mon_turret_light","pos_abs":[3,2,0],"hp":30,"friendly":2,"ammo":{"9mmfmj":1}
        }]);
    });
    let initial = s.mission.clone();
    shows(&s, &[("임시 우호  2.00s", "Temporary ally  2.00s")]);
    s.key('.').unwrap();
    let mut s = reload(&s);
    shows(&s, &[("임시 우호  1.00s", "Temporary ally  1.00s")]);
    s.key('.').unwrap();
    shows(&s, &[("적이 조준 중", "Enemy aiming")]);
    screens(&s, |lang, frame| {
        assert!(
            !frame.contains(lang.text("임시 우호", "Temporary ally")),
            "{frame}"
        )
    });
    replay_from(initial, &s);
}

/// Show a destroyed chassis and each magazine on the adjacent floor.
/// Walk over them, then verify the same wear and loads in the pack after reload.
#[test]
fn wreck_and_magazines_keep_separate_labels_on_the_floor_and_in_the_pack() {
    let mut s = pen_with("salvage", Start::default(), |raw| {
        raw["player"]["inv"] = json!([]);
        raw["player"]["weapon"] = json!({"typeid":"hammer_sledge"});
        raw["player"]["skills"] = json!({"melee":7,"bashing":7});
        raw["player"]["stamina"] = json!(10000);
        raw["active_monsters"] = json!([{
            "typeid":"mon_secubot","pos_abs":[3,2,0],"hp":1,"ammo":{"556":61},
            "anger":100,"morale":100,"aggro_character":true,
            "effects":{"stunned":{"12":{"bp":"num_bp","eff_type":"stunned","duration":60,"intensity":1}}}
        }]);
    });
    let initial = s.mission.clone();
    s.replay("d,").unwrap();
    assert_eq!(s.mission.world.kills(), 1);
    let wreck = s
        .mission
        .world
        .instances()
        .find(|it| s.mission.world.item_id(it.kind) == "broken_secubot")
        .unwrap();
    assert_eq!(
        wreck.position,
        Some(Point {
            x: s.mission.world.player().x + 1,
            y: s.mission.world.player().y
        })
    );
    assert_eq!(s.mission.world.wreck_damage(wreck.id), Some(125));
    let check = |s: &Session| {
        shows(
            s,
            &[
                ("보안 로봇 잔해", "broken M16A4 TALON"),
                ("손상 125", "wear 125"),
                ("5.56x45mm… ×1", "5.56x45mm… ×1"),
            ],
        );
        screens(s, |lang, frame| {
            assert_eq!(frame.matches("5.56x45mm… ×30").count(), 2, "{frame}");
            assert!(
                !frame.contains(lang.text("A 로봇 배치", "A deploy robot")),
                "{frame}"
            );
        });
    };
    check(&s);
    let mut s = reload(&s);
    s.replay(",d;").unwrap();
    let carried = s.mission.world.instance(wreck.id).unwrap();
    assert_eq!(carried.position, None);
    assert_eq!(s.mission.world.wreck_damage(carried.id), Some(125));
    let mut s = reload(&s);
    check(&s);
    // The saved menu reopens, while the action log contains only the two steps.
    s.key(';').unwrap();
    replay_from(initial, &s);
}
