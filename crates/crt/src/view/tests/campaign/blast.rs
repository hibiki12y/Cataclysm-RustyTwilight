//! A lit grenade from BN breaks glass that the survivor left behind.
use super::mobility::leash::{pen_with, reload};
use super::*;
use crate::mission::CampaignRules;
use serde_json::json;

/// Drop bottles, step three squares east and throw the lit grenade back onto
/// them. The row below the map and the JSON report name the loss in both
/// languages, the message survives a reload and leaves with the next action.
#[test]
fn a_destroyed_item_is_named_until_the_next_action() {
    let start = Start {
        campaign_rules: CampaignRules::default(),
        ..Start::default()
    };
    let mut s = pen_with("blast-toll", start, |raw| {
        raw["player"]["inv"] = json!([
            {"typeid":"grenade_act","active":true,"charges":20},
            {"typeid":"bottle_glass"},
            {"typeid":"bottle_glass"},
            {"typeid":"flashlight_on","active":true,
                "contents":[{"typeid":"light_battery_cell","charges":100}]},
        ]);
        raw["active_monsters"] = json!([]);
    });
    let grenade = s.mission.world.active_explosives()[0].item.unwrap();
    let bottles: Vec<u64> = s
        .mission
        .world
        .instances()
        .filter(|i| s.mission.world.item_id(i.kind) == "bottle_glass")
        .map(|i| i.id)
        .collect();
    assert!(crate::report(&s.mission).get("blast_toll").is_none());
    for id in bottles {
        s.replay(&format!(";{id}.")).unwrap();
    }
    // The room is dark. The lit flashlight shows three squares back.
    s.replay(&format!("666;{grenade}@444.")).unwrap();
    for _ in 0..30 {
        if s.mission.world.active_explosives().is_empty() {
            break;
        }
        s.key('.').unwrap();
    }
    let toll = s
        .mission
        .world
        .blast_toll()
        .cloned()
        .expect("a loss in sight");
    assert_eq!(toll.first, "bottle_glass");
    assert_eq!(
        crate::report(&s.mission)["blast_toll"],
        json!({"destroyed": toll.destroyed, "first": "bottle_glass"})
    );
    let more = match toll.destroyed {
        1 => String::new(),
        n => format!("  +{}", n - 1),
    };
    let ko = format!("폭발로 부서진 물품: bottle_glass{more}");
    let en = format!("Detonation destroyed: bottle_glass{more}");
    shows(&s, &[(&ko, &en)]);
    let mut s = reload(&s);
    shows(&s, &[(&ko, &en)]);
    s.key('.').unwrap();
    assert!(crate::report(&s.mission).get("blast_toll").is_none());
    screens(&s, |lang, screen| {
        let head = lang.text("폭발로 부서진", "Detonation destroyed");
        assert!(!screen.contains(head), "{screen}");
    });
}
