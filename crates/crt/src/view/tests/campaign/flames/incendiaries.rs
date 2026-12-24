//! Client labels and panel lines for Molotov cocktails, acid bombs,
//! incendiary grenades and firecrackers in both languages and screen sizes.
use super::*;

fn kit(name: &str, items: Value) -> Session<'static> {
    pen_with(name, Start::default(), |raw| {
        raw["player"]["inv"] = items;
        raw["active_monsters"] = json!([]);
    })
}

/// What: check the use menu, aim panel, fuse warning and salvo impact line
/// across 56×21 and 80×24 in Korean and English. Why: brief §6 requires exact
/// labels and no "Fuse 0s" or "Radius 0" clutter. How: drive a session with
/// real BN items.
#[test]
fn incendiary_labels_fit_both_languages_and_sizes() {
    let mut s = kit(
        "incendiaries",
        json!([
            {"typeid": "molotov"},
            {"typeid": "molotov_lit"},
            {"typeid": "acidbomb"},
            {"typeid": "grenade_inc"},
            {"typeid": "firecracker"},
            {"typeid": "firecracker_pack", "charges": 25},
            {"typeid": "lighter", "charges": 10},
        ]),
    );
    // Open the use menu and verify labels and previews in both languages.
    for lang in [Language::Ko, Language::En] {
        let panel = crate::view::uses::list(&s, &Default::default(), lang);
        let actions: Vec<_> = panel.rows.iter().map(|r| r.cells[1].as_str()).collect();
        let details: Vec<_> = panel.rows.iter().map(|r| r.detail.as_str()).collect();
        let expected_actions = match lang {
            Language::Ko => [
                "심지에 불 붙이기",
                "몸에 부딪쳐 깨기",
                "안전핀 뽑기",
                "불 붙이기",
            ],
            Language::En | Language::Loaded(_) => {
                ["Light rag", "Smash on yourself", "Pull pin", "Light up"]
            }
        };
        for want in expected_actions {
            assert!(actions.contains(&want), "missing {want} in {actions:?}");
        }
        let expected_details = match lang {
            Language::Ko => [
                "자신과 주변 8칸에 불이 붙습니다.",
                "6초 뒤 폭발",
                "3초 뒤 펑",
                "3초 뒤 26발",
            ],
            Language::En | Language::Loaded(_) => [
                "Fire on you and the 8 squares around.",
                "Goes off in 6s",
                "Bang in 3s",
                "26 bangs from 3s on",
            ],
        };
        for want in expected_details {
            assert!(
                details.iter().any(|d| d.contains(want)),
                "missing {want} in {details:?}"
            );
        }
    }
    // Also verify the acid bomb line and lit Molotov aim panel: no "Fuse 0s".
    let acid = s
        .mission
        .world
        .instances()
        .find(|i| s.mission.world.item_id(i.kind) == "acidbomb")
        .unwrap()
        .id;
    s.replay(&format!(";{acid}")).unwrap();
    shows(&s, &[("부딪히면 3×3칸에 산", "Acid on 3x3 at impact")]);
    s.key(';').unwrap();

    // Aim lit Molotov and unlit Molotov: no "Fuse 0s".
    let lit = s
        .mission
        .world
        .instances()
        .find(|i| s.mission.world.item_id(i.kind) == "molotov_lit")
        .unwrap()
        .id;
    s.replay(&format!(";{lit}@")).unwrap();
    shows(&s, &[("부딪히면 3×3칸에 불", "Fire on 3x3 at impact")]);
    screens(&s, |lang, screen| {
        assert!(
            !screen.contains(lang.text("신관 0s", "Fuse 0s")),
            "{screen}"
        );
    });
    s.key('*').unwrap();

    let unlit = s
        .mission
        .world
        .instances()
        .find(|i| s.mission.world.item_id(i.kind) == "molotov")
        .unwrap()
        .id;
    s.replay(&format!(";{unlit}@")).unwrap();
    shows(
        &s,
        &[("불을 붙인 뒤 던지세요.", "Light it, then throw it.")],
    );
    s.key('*').unwrap();

    // Light the firecracker pack and wait through the first salvo.
    let pack = s
        .mission
        .world
        .instances()
        .find(|i| s.mission.world.item_id(i.kind) == "firecracker_pack")
        .unwrap()
        .id;
    let slot = s
        .mission
        .world
        .item_uses()
        .into_iter()
        .find(|u| u.item == pack && u.action.action == "FIRECRACKER_PACK")
        .unwrap()
        .slot;
    let report = s.mission.world.use_item(pack, slot).unwrap();
    let _ = report;
    shows(&s, &[("폭죽 3.00s", "Firecracker 3.00s")]);
    s.replay("...").unwrap();
    shows(&s, &[("펑! ×", "Bang! ×")]);
    shows(&s, &[("남은 발수", "left")]);
}
