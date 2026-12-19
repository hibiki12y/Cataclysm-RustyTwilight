//! Drive the bundled help and scaling dialogs through the physical interface.
use super::selection::{check_vampiric_kill, load_periodic, periodic_start, pick, progress};
use super::traits::{promote, refuse, restore, trained};
use super::*;

fn set(w: &mut World, percent: u8) {
    let help = 3 + i32::from(w.lua_rpg().unwrap().points > 0);
    let old = w.lua_rpg().unwrap().level_scaling.unwrap();
    let before = w.elapsed_moves();
    let cost = u64::from(w.elapsed_cost(100));
    let row = i32::from(percent / 50) + 1;
    assert!(w.lua_use_device(1, &[help, 2, row]).unwrap().is_none());
    assert_eq!(w.lua_rpg().unwrap().level_scaling, Some(percent));
    assert_eq!(
        w.elapsed_moves() - before,
        if old == percent { 0 } else { cost }
    );
}

/// Check the original entry, checkmark, free exits and bounds at every depth.
/// A third answer is only legal in the two three-level information dialogs.
#[test]
fn help_and_back_never_spend_time_or_accept_unrelated_answers() {
    let mut w = game();
    let before = save(&w);
    let help = w.lua_use_device(1, &[3]).unwrap().unwrap();
    assert_eq!(help.options[&1].0, "About the System");
    assert_eq!(help.options[&2].0, "Adjust Level Scaling");
    let about = w.lua_use_device(1, &[3, 1]).unwrap().unwrap();
    for text in [
        "Protocol IB-73758-R",
        "Level 10",
        "Stats through Kills",
        "Scout → Ranger / Craftsman",
    ] {
        assert!(about.options[&1].1.contains(text), "{text}");
    }
    let menu = w.lua_use_device(1, &[3, 2]).unwrap().unwrap();
    assert_eq!(menu.options[&3].0, "✓ 100% (Full power)");
    for path in [&[3, 3][..], &[3, 1, 1], &[3, 2, 4]] {
        assert!(w.lua_use_device(1, path).unwrap().is_none());
    }
    for path in [[1, 1, 1], [3, 3, 1], [3, 1, 2], [3, 2, 5], [4, 1, 1]] {
        assert!(w.lua_use_device(1, &path).is_err());
    }
    set(&mut w, 100);
    assert_eq!(save(&w), before);
    for percent in [0, 50, 100] {
        set(&mut w, percent);
        let mut next = resume(&w);
        let menu = next.lua_use_device(1, &[3, 2]).unwrap().unwrap();
        let row = i32::from(percent / 50) + 1;
        assert!(menu.options[&row].0.starts_with(&format!("✓ {percent}%")));
        set(&mut next, percent);
        assert_eq!(save(&w), save(&next));
    }
}

/// A mage's manual point and fixed mana survive each scaling change. Use a
/// full mana pool to check immediate clamping and no refill on raising it.
#[test]
fn level_bonuses_change_without_scaling_assigned_stats_or_refilling_mana() {
    let mut w = trained(&[]);
    w.lua_use_device(1, &[1, 2]).unwrap();
    assert_eq!(w.max_mana(), 2700);
    w.lua_use_device(1, &[1, 3]).unwrap();
    assert_eq!(w.max_mana(), 2800);
    let mut filled = save(&w);
    filled["magic"]["mana"] = json!(2800);
    filled["magic"]["remainder"] = json!(0);
    let mut w = restore(&[], filled);
    set(&mut w, 50);
    assert_eq!((w.mana(), w.max_mana()), (2500, 2500));
    set(&mut w, 0);
    assert_eq!((w.mana(), w.max_mana()), (2300, 2300));
    let mut w = restore(&[], save(&w));
    set(&mut w, 100);
    assert_eq!((w.mana(), w.max_mana()), (2300, 2800));
    let r = w.lua_rpg().unwrap();
    assert_eq!((r.xp, r.points, r.assigned), (10200, 4, [0, 0, 1, 0]));
}

/// Try a promotion at half power, earn it at full power and lower the
/// setting again. Both retained and newly selected traits need valid histories.
#[test]
fn earned_promotion_and_traits_keep_their_own_qualification_records() {
    let mut w = trained(&[]);
    w.lua_use_device(1, &[1, 4]).unwrap();
    set(&mut w, 50);
    let half = save(&w);
    w.lua_use_device(1, &[2, 1]).unwrap();
    assert_eq!(save(&w), half);
    set(&mut w, 100);
    w.lua_use_device(1, &[2, 1]).unwrap();
    assert_eq!(w.lua_rpg().unwrap().class.as_deref(), Some("RPG_RANGER"));
    set(&mut w, 0);
    pick(&mut w, "Vampiric");
    assert_eq!(w.lua_rpg().unwrap().selected_traits().count(), 0);
    set(&mut w, 100);
    pick(&mut w, "Vampiric");
    set(&mut w, 0);
    pick(&mut w, "Efficient Metabolism");
    let good = save(&w);
    let w = restore(&[], good.clone());
    assert_eq!(w.perception(), 8);
    assert_eq!(w.lua_rpg().unwrap().selected_traits().count(), 2);
    for (path, bad) in [
        ("/level_scaling", json!(75)),
        ("/level_scaling", Value::Null),
        ("/class_origin", Value::Null),
        ("/class_origin/0", json!(9)),
        ("/class_origin/1/0", json!(255)),
        ("/class_origin/2", json!(50)),
        ("/traits/0/scaling", json!(50)),
        ("/traits/1/scaling", Value::Null),
        ("/traits/1/scaling", json!(75)),
        ("/traits/1/class_origin/2", json!(0)),
    ] {
        let mut state = good.clone();
        let mut r = progress(&state);
        *r.pointer_mut(path).unwrap() = bad;
        state["lua_storage"][ID]["avatar"]["text"] = json!(r.to_string());
        refuse(&[], state);
    }
}

/// At half power the level-ten timer adds 10 kJ, a tenth of a health point
/// and removes three radiation. A disabled timer keeps the saved fraction.
#[test]
fn scaled_periodic_rewards_survive_split_time_and_zero_power() {
    let mut initial = save(&periodic_start());
    for m in initial["zones"][0]["monsters"].as_array_mut().unwrap() {
        m["hp"] = json!(1);
    }
    let mut w = load_periodic(initial);
    for d in [Direction::West, Direction::NorthEast] {
        w.apply(Action::Step(d));
    }
    promote(&mut w, 4, 1);
    for name in ["Bionic Symbiote", "Vital Essence", "Purifying Blood"] {
        pick(&mut w, name);
    }
    set(&mut w, 50);
    w.advance_time(29999 - w.elapsed_moves() as u32).unwrap();
    let mut split = load_periodic(save(&w));
    split.advance_time(1).unwrap();
    w.advance_time(1).unwrap();
    assert_eq!(save(&split), save(&w));
    assert_eq!(w.bionic_power_j(), 10000);
    assert_eq!(w.exposure().unwrap().radiation, 11);
    assert_eq!(progress(&save(&w))["health_fraction"], 10);
    set(&mut w, 0);
    let mut w = load_periodic(save(&w));
    w.advance_time(60000).unwrap();
    assert_eq!(w.bionic_power_j(), 10000);
    assert_eq!(w.exposure().unwrap().radiation, 11);
    assert_eq!(progress(&save(&w))["health_fraction"], 10);
    set(&mut w, 100);
    w.advance_time(30000).unwrap();
    assert_eq!(w.bionic_power_j(), 30000);
    assert_eq!(w.exposure().unwrap().radiation, 6);
    assert_eq!(progress(&save(&w))["health_fraction"], 30);
}

/// Kill the same 100-HP creature at each reduced setting. The original
/// Lua minimum of one HP applies at zero, while all XP remains unscaled.
#[test]
fn vampiric_keeps_the_one_hp_minimum_at_zero() {
    let mut w = trained(&[]);
    promote(&mut w, 4, 1);
    pick(&mut w, "Vampiric");
    for (percent, heal) in [(50, 2), (0, 1)] {
        set(&mut w, percent);
        check_vampiric_kill(restore(&[], save(&w)), heal);
    }
}

/// Load a campaign from before the setting existed. Its menu, old serialized
/// fields and full scout bonus must survive, even after the first promotion.
#[test]
fn legacy_trait_sessions_keep_the_old_rows_and_full_bonuses() {
    let mut old = game();
    old.use_legacy_rpg_scaling().unwrap();
    assert_eq!(
        old.lua_use_device(1, &[]).unwrap().unwrap().options[&3].0,
        "Close"
    );
    assert!(old.lua_use_device(1, &[3, 2, 1]).is_err());
    old.lua_use_device(1, &[1, 4]).unwrap();
    pick(&mut old, "Efficient Metabolism");
    win(&mut old);
    let state = save(&old);
    let r = progress(&state);
    assert!(r.get("level_scaling").is_none());
    assert!(r.get("class_origin").is_none());
    assert!(r["traits"][0].get("scaling").is_none());
    let mut new = game();
    assert!(new
        .restore_snapshot(&old.snapshot().unwrap(), |_| unreachable!())
        .is_err());
    new.use_legacy_rpg_scaling().unwrap();
    new.restore_snapshot(&old.snapshot().unwrap(), |_| unreachable!())
        .unwrap();
    assert_eq!(save(&new), state);
    assert_eq!(new.perception(), 9);
}

/// A level-nine scout can earn Vital Essence at full power. Feed the
/// original timer a half-strength interval and keep the odd remainder
/// when the next interval uses the default percentage again.
#[test]
fn half_power_retains_an_odd_health_hundredth_across_reload() {
    let mut start = periodic_start();
    start
        .spawn_zombie(
            pos(3, 0),
            ZombieStats {
                hp: 22500,
                speed: 1,
                vision_night: 1,
                melee_dice: 1,
                melee_dice_sides: 1,
                attack_cost: 100,
            },
        )
        .unwrap();
    let restore = |state: Value| {
        let mut next = start.clone();
        next.restore_snapshot(
            &serde_json::from_value(state.clone()).unwrap(),
            |_| unreachable!(),
        )
        .unwrap();
        assert_eq!(save(&next), state);
        next
    };
    let mut state = save(&start);
    for m in state["zones"][0]["monsters"].as_array_mut().unwrap() {
        m["hp"] = json!(1);
    }
    let mut w = restore(state);
    for d in [Direction::West, Direction::North] {
        w.apply(Action::Step(d));
    }
    assert_eq!(w.lua_rpg().unwrap().level, 9);
    w.lua_use_device(1, &[1, 4]).unwrap();
    pick(&mut w, "Vital Essence");
    pick(&mut w, "Purifying Blood");
    set(&mut w, 50);
    w.advance_time(30000 - w.elapsed_moves() as u32).unwrap();
    let mut w = restore(save(&w));
    assert_eq!(progress(&save(&w))["health_fraction"], 9);
    assert_eq!(w.exposure().unwrap().radiation, 11);
    set(&mut w, 100);
    w.advance_time(30000).unwrap();
    let w = restore(save(&w));
    assert_eq!(progress(&save(&w))["health_fraction"], 27);
    assert_eq!(w.exposure().unwrap().radiation, 6);
}

/// Drain stamina just before the first timer and compare the two reduced
/// choices. The ordinary per-turn stamina recovery must stay unchanged.
#[test]
fn warrior_stamina_recovers_at_the_selected_rate() {
    let mut w = game();
    w.lua_use_device(1, &[1, 1]).unwrap();
    win(&mut w);
    for (percent, bonus) in [(50, 150), (0, 0)] {
        set(&mut w, percent);
        let mut next = w.clone();
        next.advance_time(29900 - next.elapsed_moves() as u32)
            .unwrap();
        let mut snapshot = save(&next);
        snapshot["survivor"]["stamina"] = json!(0);
        let mut next = game();
        next.restore_snapshot(
            &serde_json::from_value(snapshot).unwrap(),
            |_| unreachable!(),
        )
        .unwrap();
        next.advance_time(100).unwrap();
        assert_eq!(
            next.survivor().unwrap().stamina,
            bonus + data().stamina_rules().regen
        );
    }
}
