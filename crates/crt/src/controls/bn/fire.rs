//! BN `fire`: what the fire key does depends on the hands. A gun is aimed, a
//! long weapon reaches out, and empty hands can draw a gun or lift one from a strap.
use anyhow::{ensure, Context, Result};
use crt_core::{Action, FireChoice, Outcome};

use super::{After, Deed, ListPanel, Mode, PanelDef, PanelRow, Session, Step};
use crate::controls::gear::{self, Choice, Verb};

fn row(choice: FireChoice) -> Option<u64> {
    // Physical ids start at one. Keep every historical holster and strap row unchanged.
    let (host, other, extra) = match choice {
        FireChoice::Draw(draw) => (draw.holster, draw.gun, 0),
        FireChoice::Wield { gun, .. } => (0, gun, 0),
        FireChoice::Fire { gun, .. } => (0, gun, 1),
    };
    Choice {
        verb: Verb::Draw,
        host,
        other,
        extra,
    }
    .row()
}

/// Returns `(aim_directly, open_fire_menu)` for the current equipment.
/// Under `ITEMS_GUN_QUICK_WIELD`, a solo `WORN_GUN` auto-aims while multiple
/// worn options open `"Do what?"`, matching BN `handle_action.cpp`.
fn fire_prompt(world: &crt_core::World<'_>) -> (bool, bool) {
    let quick_menu = world.in_wave(crt_core::gates::ITEMS_GUN_QUICK_WIELD);
    let choices: Vec<_> = world.fire_choices().collect();
    let worn_only = quick_menu && world.firing_worn_gun_only();
    let auto_fire_worn = matches!(choices.as_slice(), [FireChoice::Fire { .. }]);
    let aim = world.wielded_ranged().is_some() && (!worn_only || auto_fire_worn);
    let menu = !aim && (world.weapon_instance().is_none() || worn_only) && !choices.is_empty();
    (aim, menu)
}

impl Session<'_> {
    pub(in crate::controls) fn fire(&mut self) -> Result<()> {
        let world = &self.mission.world;
        let (aim, menu) = fire_prompt(world);
        if aim {
            self.begin_aim(None)
        } else if menu {
            self.open_panel(FIRE.id)
        } else if world.reaches_squares() {
            self.begin_reach()
        } else if world.reach() > 1 && !self.mission.phase.finished() {
            self.mode = Mode::Reach;
            Ok(())
        } else {
            // BN stays silent too.
            Ok(())
        }
    }
}

pub(in crate::controls) const FIRE: PanelDef = PanelDef {
    id: "fire",
    key: None,
    label: ("무기 뽑기", "Draw a weapon"),
    available: |game| {
        game.mission.scenario_world()
            && !game.mission.phase.finished()
            && fire_prompt(&game.mission.world).1
    },
    open: |_| Step::Free,
    content: |game, _, lang| {
        let world = &game.mission.world;
        let mut list = ListPanel::new(FIRE.id, lang.text("무엇을 할까요?", "Do what?"));
        for choice in world.fire_choices() {
            let Some(row) = row(choice) else { continue };
            let name = |id| crate::view::gear::name(lang, world, id);
            let text = match choice {
                FireChoice::Draw(draw) => {
                    let (gun, holster, rounds) = (name(draw.gun), name(draw.holster), draw.rounds);
                    lang.text(
                        &format!("뽑기: {holster}의 {gun} ({rounds})"),
                        &format!("Draw: {gun} from {holster} ({rounds})"),
                    )
                    .to_owned()
                }
                FireChoice::Fire { gun, rounds } => {
                    let verb = lang.text("사격", "Fire");
                    format!("{verb}: {} ({rounds})", name(gun))
                }
                FireChoice::Wield { gun, rounds } => {
                    let verb = lang.text("손에 들기", "Wield");
                    format!("{verb}: {} ({rounds})", name(gun))
                }
            };
            // BN assigns digits before filtering. Keep the holster and gun
            // in the row id so changing the visible order cannot redirect it.
            list.rows.push(PanelRow {
                shortcut: "1234567890".chars().nth(list.rows.len()),
                ..PanelRow::new(row, [text])
            });
        }
        list.action('.', lang.text("선택", "Select"));
        list
    },
    choose: |game, chosen, deed| {
        ensure!(*deed == Deed::Act('.'), "choose a weapon");
        let choice = game
            .mission
            .world
            .fire_choices()
            .find(|&choice| row(choice) == Some(chosen))
            .context("the weapon is no longer available")?;
        match choice {
            FireChoice::Draw(_) => {
                gear::choose(game, chosen, deed)?;
            }
            FireChoice::Fire { gun, .. } => {
                ensure!(
                    game.mission.world.firing_weapon_id() == Some(gun),
                    "cannot fire this worn gun"
                );
            }
            FireChoice::Wield { gun, .. } => {
                ensure!(
                    matches!(game.mission.world.wield_change(gun), Outcome::Wielded(_)),
                    "cannot wield this gun"
                );
                game.mission.apply(Action::Wield(gun));
                ensure!(
                    game.mission.world.weapon_instance() == Some(gun),
                    "could not wield the selected gun"
                );
            }
        }
        // The drawn gun is aimed at once.
        Ok(Step::Then(After::Aim))
    },
};

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        client::{
            tests::{assert_same, shelter, Table},
            Input,
        },
        controls::gear_testing::give,
        view::Language,
    };
    use crt_core::{Action, Outcome};

    /// What: with empty hands `f` offers the gun of a worn holster, and the
    /// choice draws it and aims at once.
    /// Why: BN's fire menu does so; CRT opened a sight without any gun.
    /// How: holster a pistol, press the fire key, pick the row, and replay.
    #[test]
    fn empty_hands_draw_from_a_holster_and_aim() {
        let start = || {
            let mut run = shelter();
            let [holster, pistol] = ["bholster", "glock_19"].map(|id| give(&mut run, id));
            let world = &mut run.mission.world;
            let worn = world.apply(Action::ToggleInstance(holster));
            assert!(matches!(worn, Outcome::Worn(_)), "{worn:?}");
            if let Some(held) = world.weapon_instance() {
                world.apply(Action::ToggleInstance(held));
            }
            world.holster_item(holster, pistol).unwrap();
            (run, pistol)
        };
        let (mut run, pistol) = start();
        let mut desk = Table::new(&run);
        desk.press(Input::Char('*'), &mut run);
        assert_eq!(run.panel().unwrap().id, FIRE.id);
        let list = crate::view::panels::current(&run, Language::En).unwrap();
        assert_eq!(list.title, "Do what?");
        assert_eq!(list.rows.len(), 1);
        assert!(list.rows[0].cells[0].starts_with("Draw: "), "{list:?}");
        assert!(list.rows[0].cells[0].ends_with("(0)"), "{list:?}");
        desk.press(Input::Enter, &mut run);
        assert_eq!(run.mission.world.weapon_instance(), Some(pistol));
        assert_eq!(run.mode, Mode::Aim);
        desk.press(Input::Esc, &mut run);
        let (mut copy, _) = start();
        copy.replay(run.commands()).unwrap();
        assert_same(&run, &copy, "drawn in the history");
    }

    /// What: `f` does nothing with bare hands and reaches with a long weapon.
    /// Why: BN's fire() has no sight for either.
    /// How: press it with empty hands, then with a spear in them.
    #[test]
    fn the_fire_key_reaches_or_stays_silent_without_a_gun() {
        let mut run = shelter();
        if let Some(held) = run.mission.world.weapon_instance() {
            run.mission.world.apply(Action::ToggleInstance(held));
        }
        let mut desk = Table::new(&run);
        desk.press(Input::Char('*'), &mut run);
        assert_eq!(run.mode, Mode::Move);
        let spear = give(&mut run, "spear_wood");
        let held = run.mission.world.apply(Action::ToggleInstance(spear));
        assert!(matches!(held, Outcome::Wielded(_)), "{held:?}");
        desk.press(Input::Char('*'), &mut run);
        assert_eq!(run.mode, Mode::Aim);
        assert!(run.aim.unwrap().reach);
    }

    /// What: wearing a `WORN_GUN` (`briefcase_smg`) alongside a holstered gun
    /// or strapped rifle opens the `"Do what?"` fire menu in worn order with
    /// `Fire:`, `Draw:`, and `Wield:` options (and works in KO too), while a
    /// solo `WORN_GUN` or a wielded gun still aims immediately.
    /// Why: issue #589 showed `fire()` and `FIRE.available` checking
    /// `wielded_ranged().is_none()` before `fire_choices()`, and
    /// `fire_choices()` omitting `WORN_GUN`, hiding holstered and strapped guns.
    /// How: test (1) solo `briefcase_smg` auto-aims, (2) `briefcase_smg` +
    /// holstered `glock_19` + strapped `m107a1` opens `FIRE` in worn order and
    /// lets the player fire the worn gun, draw the pistol, or wield the rifle,
    /// (3) holding a `spear_wood` still opens `FIRE` while holding a gun aims
    /// the wielded gun directly, and (4) pre-gate wave preserves legacy
    /// auto-aim.
    #[test]
    fn worn_gun_opens_fire_menu_with_other_options_and_auto_aims_alone() {
        let bare = || {
            let mut run = shelter();
            if let Some(held) = run.mission.world.weapon_instance() {
                run.mission.world.apply(Action::ToggleInstance(held));
            }
            run
        };

        // 1. Solo WORN_GUN auto-aims without opening the menu.
        let mut solo = bare();
        let smg = give(&mut solo, "briefcase_smg");
        assert!(matches!(
            solo.mission.world.apply(Action::Wear(smg)),
            Outcome::Worn(_)
        ));
        let mut desk = Table::new(&solo);
        desk.press(Input::Char('*'), &mut solo);
        assert_eq!(solo.mode, Mode::Aim);
        assert!(solo.panel().is_none());
        assert_eq!(solo.mission.world.firing_weapon_id(), Some(smg));

        // 2. WORN_GUN + holstered pistol + strapped rifle opens "Do what?" in worn order.
        let setup_multi = |worn_first: bool,
                           rules: Option<crate::mission::CampaignRules>,
                           extra: Option<&str>| {
            let mut run = match rules {
                Some(rules) => crate::client::tests::shelter_with_rules(42, rules),
                None => shelter(),
            };
            let smg = give(&mut run, "briefcase_smg");
            let holster = give(&mut run, "bholster");
            let pistol = give(&mut run, "glock_19");
            let rifle = give(&mut run, "ar15");
            let strap = give(&mut run, "shoulder_strap");
            let extra_id = extra.map(|id| give(&mut run, id));
            let world = &mut run.mission.world;
            if let Some(held) = world.weapon_instance() {
                world.apply(Action::ToggleInstance(held));
            }
            let wear_smg = |w: &mut crt_core::World<'_>| {
                let out = w.apply(Action::Wear(smg));
                assert!(matches!(out, Outcome::Worn(_)), "wear smg: {out:?}");
            };
            let strap_rifle = |w: &mut crt_core::World<'_>| {
                let out = w.apply(Action::Wield(rifle));
                assert!(matches!(out, Outcome::Wielded(_)), "wield rifle: {out:?}");
                let out = w.apply(Action::InstallGunMod(strap));
                assert!(
                    matches!(out, Outcome::GunModInstalled(_)),
                    "install strap: {out:?}"
                );
                let out = w.apply(Action::Wear(rifle));
                assert!(matches!(out, Outcome::Worn(_)), "wear rifle: {out:?}");
            };
            let wear_holster = |w: &mut crt_core::World<'_>| {
                let out = w.apply(Action::ToggleInstance(holster));
                assert!(matches!(out, Outcome::Worn(_)), "wear holster: {out:?}");
                w.holster_item(holster, pistol).unwrap();
            };
            if worn_first {
                wear_smg(world);
                wear_holster(world);
                strap_rifle(world);
            } else {
                strap_rifle(world);
                wear_holster(world);
                wear_smg(world);
            }
            (run, smg, pistol, rifle, extra_id)
        };

        // Worn order: smg, holster, rifle -> Fire, Draw, Wield.
        let (mut run, smg, pistol, rifle, _) = setup_multi(true, None, None);
        let mut desk = Table::new(&run);
        desk.press(Input::Char('*'), &mut run);
        assert_eq!(run.panel().map(|p| p.id.as_str()), Some(FIRE.id));
        let en = crate::view::panels::current(&run, Language::En).unwrap();
        assert_eq!(en.title, "Do what?");
        assert_eq!(en.rows.len(), 3);
        assert!(en.rows[0].cells[0].starts_with("Fire: "), "{en:?}");
        assert!(en.rows[1].cells[0].starts_with("Draw: "), "{en:?}");
        assert!(en.rows[2].cells[0].starts_with("Wield: "), "{en:?}");
        let ko = crate::view::panels::current(&run, Language::Ko).unwrap();
        assert_eq!(ko.title, "무엇을 할까요?");
        assert!(ko.rows[0].cells[0].starts_with("사격: "), "{ko:?}");
        assert!(ko.rows[1].cells[0].starts_with("뽑기: "), "{ko:?}");
        assert!(ko.rows[2].cells[0].starts_with("손에 들기: "), "{ko:?}");

        // Choosing Fire aims the worn gun without wielding it.
        desk.press(Input::Char('1'), &mut run);
        assert_eq!(run.mode, Mode::Aim);
        assert_eq!(run.mission.world.weapon_instance(), None);
        assert_eq!(run.mission.world.firing_weapon_id(), Some(smg));

        // Choosing Draw draws and aims the holstered pistol; Wield wields and aims the rifle.
        let (mut draw_run, _, pistol_d, _, _) = setup_multi(true, None, None);
        let mut d_desk = Table::new(&draw_run);
        d_desk.press(Input::Char('*'), &mut draw_run);
        d_desk.press(Input::Char('2'), &mut draw_run);
        assert_eq!(draw_run.mode, Mode::Aim);
        assert_eq!(draw_run.mission.world.weapon_instance(), Some(pistol_d));

        let (mut wield_run, _, _, rifle_w, _) = setup_multi(true, None, None);
        let mut w_desk = Table::new(&wield_run);
        w_desk.press(Input::Char('*'), &mut wield_run);
        w_desk.press(Input::Char('3'), &mut wield_run);
        assert_eq!(wield_run.mode, Mode::Aim);
        assert_eq!(wield_run.mission.world.weapon_instance(), Some(rifle_w));

        // Opposite worn order puts Wield and Draw before Fire.
        let (mut rev, _, _, _, _) = setup_multi(false, None, None);
        let mut r_desk = Table::new(&rev);
        r_desk.press(Input::Char('*'), &mut rev);
        let rev_en = crate::view::panels::current(&rev, Language::En).unwrap();
        assert!(rev_en.rows[0].cells[0].starts_with("Wield: "), "{rev_en:?}");
        assert!(rev_en.rows[1].cells[0].starts_with("Draw: "), "{rev_en:?}");
        assert!(rev_en.rows[2].cells[0].starts_with("Fire: "), "{rev_en:?}");

        // 3. Non-gun in hands still opens FIRE; wielding a gun aims it directly.
        let (mut spear_run, _, _, _, spear) = setup_multi(true, None, Some("spear_wood"));
        let spear = spear.unwrap();
        assert!(matches!(
            spear_run.mission.world.apply(Action::Wield(spear)),
            Outcome::Wielded(_)
        ));
        let mut s_desk = Table::new(&spear_run);
        s_desk.press(Input::Char('*'), &mut spear_run);
        assert_eq!(spear_run.panel().map(|p| p.id.as_str()), Some(FIRE.id));

        let (mut held_gun_run, _, _, _, held_gun) = setup_multi(true, None, Some("glock_19"));
        let held_gun = held_gun.unwrap();
        assert!(matches!(
            held_gun_run.mission.world.apply(Action::Wield(held_gun)),
            Outcome::Wielded(_)
        ));
        let mut h_desk = Table::new(&held_gun_run);
        h_desk.press(Input::Char('*'), &mut held_gun_run);
        assert_eq!(held_gun_run.mode, Mode::Aim);
        assert!(held_gun_run.panel().is_none());
        assert_eq!(
            held_gun_run.mission.world.firing_weapon_id(),
            Some(held_gun)
        );

        // 4. Pre-gate release (0.284.0) keeps legacy auto-aim of the worn gun.
        let old_rules = crate::mission::CampaignRules::of_release("0.284.0").unwrap();
        let (mut old, old_smg, _, _, _) = setup_multi(true, Some(old_rules), None);
        let mut o_desk = Table::new(&old);
        o_desk.press(Input::Char('*'), &mut old);
        assert_eq!(old.mode, Mode::Aim);
        assert!(old.panel().is_none());
        assert_eq!(old.mission.world.firing_weapon_id(), Some(old_smg));

        let _ = pistol;
        let _ = rifle;
    }
}
