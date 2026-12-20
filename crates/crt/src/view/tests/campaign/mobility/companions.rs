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
