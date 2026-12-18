//! Check the selected copy, its next swing, and the result of the last one.

use super::*;
use crate::mission::PickupMode;
use crt_core::WeaponWear;

fn start(seed: u64, item: &str, mode: WeaponWear) -> Session<'static> {
    let data = catalog();
    Session::new(
        Mission::build_valley(
            data,
            seed,
            Some(Survivor::new(data)),
            Some(item),
            PickupMode::Automatic,
            crate::mission::ShelterKit::Standard,
            mode,
        )
        .unwrap(),
    )
}

fn reload(run: &Session) -> Session<'static> {
    checkpoint::decode(&checkpoint::encode(catalog(), run).unwrap(), catalog()).unwrap()
}

/// Wield the higher numbered bat. Compare the damage dealt, the next attack
/// preview, and both physical copies after dropping and recovering the worn one.
#[test]
fn wear_follows_the_selected_bat_between_lists() {
    let mut run = start(42, "bat", WeaponWear::Always);
    run.replay(",13").unwrap();
    check_screen(
        &run,
        &[
            ("> #13", "> #13"),
            (
                "#13  미장착  손상 0/4  타격 26",
                "#13  Not equipped  Wear 0/4  Bash 26",
            ),
        ],
    );
    run.replay(",w;13esssssss").unwrap();
    check_screen(
        &run,
        &[
            (
                "#13  무기 손상 1/4  타격 23",
                "#13  Weapon damaged 1/4  Bash 23",
            ),
            ("Z -66 HP  피격 -4 HP", "Z -66 HP  You -4 HP"),
            ("공격 63/0.90s", "ATK 63/0.90s"),
        ],
    );
    run.replay("si").unwrap();
    check_screen(
        &run,
        &[
            (
                "#13  들고 있음  손상 2/4  타격 20",
                "#13  In hand  Wear 2/4  Bash 20",
            ),
            ("야구 방망이 × 2", "Baseball bat × 2"),
            ("공격 60 / 0.90 s", "ATK 60 / 0.90 s"),
            ("Q 종료", "Q quit"),
        ],
    );
    run.replay(";12").unwrap();
    check_screen(
        &run,
        &[(
            "#12  미장착  손상 0/4  타격 26",
            "#12  Not equipped  Wear 0/4  Bash 26",
        )],
    );
    run.replay(";;13.,13").unwrap();
    let mut resumed = reload(&run);
    check_screen(
        &resumed,
        &[
            ("> #13", "> #13"),
            (
                "#13  미장착  손상 2/4  타격 20",
                "#13  Not equipped  Wear 2/4  Bash 20",
            ),
        ],
    );
    resumed.replay(".;13ei").unwrap();
    check_screen(&resumed, &[("공격 60 / 0.90 s", "ATK 60 / 0.90 s")]);
    resumed.replay(";12ei").unwrap();
    check_screen(&resumed, &[("공격 66 / 0.90 s", "ATK 66 / 0.90 s")]);
}

/// Stow a damaged bat and let the guard kill the survivor. Losing access
/// to equip shortcuts must not reset the bat's damage in the final inventory.
#[test]
fn stowed_bat_keeps_its_attack_preview_after_death() {
    let mut run = start(42, "bat", WeaponWear::Always);
    run.replay("aedssssssei").unwrap();
    let bat = [
        ("야구 방망이 × 1", "Baseball bat × 1"),
        ("공격 63 / 0.90 s", "ATK 63 / 0.90 s"),
    ];
    assert_eq!(run.mission.world.weapon_instance(), None);
    check_screen(&run, &bat);
    run.replay("i").unwrap();
    run.replay(&".".repeat(40)).unwrap();
    assert_eq!(run.mission.phase, Phase::Dead);
    run.replay("i").unwrap();
    check_screen(&run, &bat);
    run.replay(";2").unwrap();
    check_screen(
        &run,
        &[(
            "#2  미장착  손상 1/4  타격 23",
            "#2  Not equipped  Wear 1/4  Bash 23",
        )],
    );
}

/// Check the extra weapon row at both heights. Its short version must use
/// the worn bolted bat's damage just like the full-size inventory.
#[test]
fn compact_equipment_row_uses_current_bashing() {
    let mut run = start(42, "bat_metal_bolted", WeaponWear::Always);
    run.replay("w=sssssssi").unwrap();
    check_screen(
        &run,
        &[
            (
                "#12  들고 있음  손상 1/4  타격 29",
                "#12  In hand  Wear 1/4  Bash 29",
            ),
            ("볼트 방망이 × 2", "bolted bat × 2"),
            ("Q 종료", "Q quit"),
        ],
    );
    for language in [Language::Ko, Language::En] {
        let view = View {
            language,
            color: false,
        };
        assert!(view.frame(&run, 56, 21).contains("69/0.87s SP-103"));
        assert!(view.frame(&run, 80, 24).contains("69 / 0.87 s"));
    }
}

/// A reach miss should clear the previous hit's warning without taking
/// another point of wear. The flail can still strike again after the miss.
#[test]
fn reach_only_reports_wear_on_contact() {
    let mut run = start(42, "bat", WeaponWear::Always);
    run.replay("aaa z ddd ssss /s").unwrap();
    check_screen(
        &run,
        &[
            (
                "#4  무기 손상 1/4  타격 27",
                "#4  Weapon damaged 1/4  Bash 27",
            ),
            ("Z -70 HP", "Z -70 HP"),
        ],
    );
    run.replay("/a").unwrap();
    check_screen(
        &run,
        &[
            ("사거리 안에 적이 없습니다.", "No enemy within reach."),
            ("0.00 s", "0.00 s"),
        ],
    );
    assert_eq!(run.mission.world.last_weapon_wear(), None);
    run.replay("/s").unwrap();
    check_screen(
        &run,
        &[
            (
                "#4  무기 손상 2/4  타격 24",
                "#4  Weapon damaged 2/4  Bash 24",
            ),
            ("좀비 처치!", "Zombie killed!"),
        ],
    );
}

/// Tell a very durable bat apart from disabled wear. Combat in the latter
/// case must preserve the original damage and leave the pickup hints visible.
#[test]
fn wear_risk_distinguishes_normal_and_disabled_modes() {
    let mut run = start(42, "bat", WeaponWear::Normal);
    run.replay(",13").unwrap();
    check_screen(&run, &[("마모 확률 1/480", "Wear risk 1/480")]);
    let mut run = start(42, "bat", WeaponWear::Off);
    run.replay("w;13esssssss").unwrap();
    check_screen(&run, &[("공격 66/0.90s", "ATK 66/0.90s"), ("[,]", "[,]")]);
    run.replay("i").unwrap();
    check_screen(
        &run,
        &[("손상 0/4  타격 26  마모 없음", "Wear 0/4  Bash 26  No wear")],
    );
}

/// A sippy cup has both a weapon condition and liquid contents. Fill
/// one before pickup and keep the pour controls visible after a strike.
#[test]
fn a_worn_cup_still_shows_its_contents() {
    let mut run = start(42, "sippy_cup", WeaponWear::Always);
    let water = catalog().item_kind("water_clean").unwrap();
    run.mission.world.place_liquid(12, water, 1).unwrap();
    run.replay("w;12esssssss;12").unwrap();
    check_screen(
        &run,
        &[
            (
                "#12  들고 있음  손상 1/4  타격 0",
                "#12  In hand  Wear 1/4  Bash 0",
            ),
            ("깨끗한 물 ×1", "clean water ×1"),
            ("250/250ml", "250/250ml"),
            ("F 따르기 250ml", "F pour 250ml"),
            ("Q 종료", "Q quit"),
        ],
    );
}

/// Use a valley with five hits. Resume at the wear limit, then verify the
/// broken bat is named even though only its unused twin remains in the bag.
#[test]
fn breaking_blow_keeps_the_spare_and_the_combat_log() {
    let mut run = start(46, "bat", WeaponWear::Always);
    let route = run.solution();
    run.replay("w;13es").unwrap();
    let mut hits = 0;
    for key in route.strip_prefix("4e66v4").unwrap().chars() {
        run.key(key).unwrap();
        let Some(event) = run.mission.world.last_weapon_wear() else {
            continue;
        };
        hits += 1;
        assert_eq!(event.id, 13);
        if hits == 4 {
            check_screen(
                &run,
                &[
                    ("#13  무기 손상 4/4", "#13  Weapon damaged 4/4"),
                    ("파괴 직전   방망이", "At limit   Bat"),
                ],
            );
            run.replay("i").unwrap();
            run = reload(&run);
            check_screen(
                &run,
                &[
                    ("손상 4/4  타격 15", "Wear 4/4  Bash 15"),
                    ("파괴 직전", "At limit"),
                ],
            );
            run.replay("i").unwrap();
        } else if hits == 5 {
            assert!(event.destroyed);
            check_screen(
                &run,
                &[("#13  무기 파괴   방망이", "#13  Weapon broken   Bat")],
            );
            let world = &run.mission.world;
            assert_eq!(world.weapon_instance(), None);
            assert_eq!(world.count(Item::Bat), 1);
            assert_eq!(world.weapon_condition(12).unwrap().damage, 0);
            assert_eq!(world.weapon_condition(13), None);
        }
    }
    assert_eq!(hits, 5);
    assert_eq!(run.mission.phase, Phase::Transmitted);
    run.replay("r,13").unwrap();
    check_screen(&run, &[("손상 0/4  타격 26", "Wear 0/4  Bash 26")]);
}
