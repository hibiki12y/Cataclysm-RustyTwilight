//! Relic effects that CRT cannot apply yet, in the item information.
use super::mobility::leash::pen_with;
use super::*;
use serde_json::json;

/// The RM13 armor has effects without a rule, such as less noise, the debug
/// scouter has six shooting values, and the tinfoil hat has none. Open the carried list on each of them, in both
/// languages and at both sizes: only the armor names what does not work.
#[test]
fn the_item_list_names_the_relic_values_without_a_rule() {
    let mut s = pen_with("relic-note", Start::default(), |save| {
        save["active_monsters"] = json!([]);
        save["player"]["inv"] = json!([{"typeid":"rm13_armor"},
            {"typeid":"tinfoil_hat"}, {"typeid":"test_enchanted_hawkeye"}]);
    });
    let id = |s: &Session, kind: &str| {
        let w = &s.mission.world;
        let found = w.instances().find(|it| w.item_id(it.kind) == kind);
        found.unwrap().id
    };
    let (armor, hat) = (id(&s, "rm13_armor"), id(&s, "tinfoil_hat"));
    let scouter = id(&s, "test_enchanted_hawkeye");
    s.replay(&format!(";{armor}")).unwrap();
    shows(&s, &[("미지원 효과:", "No effect yet:"), ("소음", "noise")]);
    shows(&s, &[("특수 시야", "special sight")]);
    s.cancel();
    s.replay(&format!(";{scouter}")).unwrap();
    for name in [
        ("조준 속도", "aim speed"),
        ("탄환 피해", "bullet damage"),
        ("탄 퍼짐", "dispersion"),
        ("사거리", "range"),
        ("반동", "recoil"),
        ("재장전", "reload time"),
    ] {
        shows(&s, &[name]);
    }
    s.cancel();
    s.replay(&format!(";{hat}")).unwrap();
    screens(&s, |_, frame| {
        assert!(!frame.contains("미지원 효과") && !frame.contains("No effect yet"));
    });
}
