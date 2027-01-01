//! BN `fire`: what the fire key does depends on the hands. A gun is aimed, a
//! long weapon reaches out, and empty hands can draw a gun or lift one from a strap.
use anyhow::{ensure, Context, Result};
use crt_core::{Action, FireChoice, Outcome};

use super::{After, Deed, ListPanel, Mode, PanelDef, PanelRow, Session, Step};
use crate::controls::gear::{self, Choice, Verb};

fn row(choice: FireChoice) -> Option<u64> {
    // Physical ids start at one. Keep every historical holster row unchanged.
    let (host, other) = match choice {
        FireChoice::Draw(draw) => (draw.holster, draw.gun),
        FireChoice::Wield { gun, .. } => (0, gun),
    };
    Choice {
        verb: Verb::Draw,
        host,
        other,
        extra: 0,
    }
    .row()
}

impl Session<'_> {
    pub(in crate::controls) fn fire(&mut self) -> Result<()> {
        let world = &self.mission.world;
        if world.wielded_ranged().is_some() {
            self.begin_aim(None)
        } else if world.weapon_instance().is_none() && world.fire_choices().next().is_some() {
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
        let world = &game.mission.world;
        game.mission.scenario_world()
            && !game.mission.phase.finished()
            && world.wielded_ranged().is_none()
            && world.weapon_instance().is_none()
            && world.fire_choices().next().is_some()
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
}
