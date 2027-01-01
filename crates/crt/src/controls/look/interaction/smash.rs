//! Pick a square once, then use the recorded action for that exact target.
use super::*;
use crate::controls::{HomesteadInput, TacticsMenu, TacticsPage};

impl Session<'_> {
    pub(super) fn smash_at(&mut self, at: Point) -> Result<()> {
        let world = &self.mission.world;
        // A body that can rise takes precedence over the terrain, including
        // underfoot. Use its index in the same visible list that replay uses.
        if let Some(index) = TacticsMenu::bodies(world)
            .iter()
            .position(|body| body.position == at && body.revive_at.is_some() && body.can_rise())
        {
            self.begin_tactics_page(TacticsPage::Corpses)?;
            self.tactics.index = index;
            return self.tactics_key('x');
        }
        let here = world.player();
        if let Some(target) = Direction::ALL
            .into_iter()
            .find(|&dir| here.neighbor(dir) == Some(at))
        {
            self.begin_homestead()?;
            self.homestead.target = target;
            self.homestead.input = HomesteadInput::Bash;
            // A weak blow is still a committed action. An invalid square
            // leaves the world unchanged and must never expose the work menu.
            if self.homestead_key('.').is_ok() {
                self.count_elapsed();
                return Ok(());
            }
        }
        self.decline_interaction(
            "그곳에는 부술 것이 없습니다.",
            "There's nothing there to smash!",
        );
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        client::{
            tests::{assert_same, shelter, window_shelter, Table},
            Button, Command, Input,
        },
        controls::{
            panels::tests::{frames, reload, replayed},
            Mode,
        },
        view::panels::current,
    };

    /// Strike the shelter window with each client input. A saved prompt must
    /// commit exactly the same single blow as the original site command.
    #[test]
    fn smash_direction_strikes_once_and_replays_the_chosen_square() {
        let mut game = window_shelter();
        let mut table = Table::new(&game);
        let here = game.mission.world.player();
        let east = here.neighbor(Direction::East).unwrap();
        table.press(Input::Char('X'), &mut game);
        assert!(game.choosing_adjacent());
        assert_eq!(game.map_cursor().unwrap().at, here);
        assert_eq!(current(&game, Language::En).unwrap().title, "Smash where?");
        let keys: String = Language::En
            .choices(&game)
            .iter()
            .filter_map(|a| a.key)
            .collect();
        assert_eq!(keys, "789456123");
        assert!(frames(&game).iter().all(|frame| frame.contains("Esc")));
        assert_eq!(game.mission.world.elapsed_moves(), 0);
        assert!(game.commands().is_empty());
        let mut arrow = reload(&game);
        assert_same(&arrow, &game, "saved smash direction");
        table.press(Input::Right, &mut arrow);
        assert_eq!(arrow.mode, Mode::Move);
        assert_eq!(arrow.commands(), "|6x.");
        let hit = arrow.mission.homestead_report().unwrap();
        assert_eq!(hit.input, HomesteadInput::Bash);
        assert_eq!(hit.target, east);
        assert!(hit.moves > 0);
        // The Move row of the sidebar shows what the blow cost.
        assert_eq!(u64::from(arrow.moves_spent()), hit.moves);
        assert_eq!(arrow.mission.world.elapsed_moves(), hit.moves);
        assert_eq!(arrow.mission.world.player(), here);
        assert_same(&arrow, &replayed(&arrow), "recorded smash");
        assert_same(&arrow, &reload(&arrow), "saved smash result");
        for cmd in [
            Command::Press {
                key: Input::Char('l'),
            },
            Command::Press {
                key: Input::Char('6'),
            },
            Command::Click {
                x: east.x,
                y: east.y,
                button: Button::Primary,
            },
        ] {
            let mut other = reload(&game);
            table.done(cmd, &mut other);
            assert_same(&arrow, &other, "vi, numpad and click smash the same window");
        }
    }

    /// BN tells a blow by its sound. Strike the shelter window until it
    /// breaks: each blow must print the words of the window's own data, and
    /// the last one the sound of the break. No line may show coordinates.
    #[test]
    fn a_blow_prints_the_sound_of_the_tile() {
        use crate::{client::status::Status, view::snapshot::Snapshot};
        let mut game = window_shelter();
        let mut table = Table::new(&game);
        for _ in 0..40 {
            table.press(Input::Char('X'), &mut game);
            table.press(Input::Right, &mut game);
            let blow = game.mission.world.struck().expect("a blow").clone();
            let shown = Snapshot::new(&game, Status::default(), Language::En);
            let said = format!("You hear {}", blow.sound);
            assert!(
                shown
                    .messages
                    .iter()
                    .any(|line| line.text.starts_with(&said)),
                "{blow:?}"
            );
            assert!(shown
                .messages
                .iter()
                .all(|line| !line.text.contains("Bash")));
            assert_same(&game, &reload(&game), "saved sound");
            if game.mission.homestead_report().unwrap().completed {
                assert_ne!(blow.sound, "a noise");
                return;
            }
        }
        panic!("the window never broke");
    }

    /// Failed site validation used to leave the hidden work menu selected.
    /// An occupied tile must return to movement without spending a turn.
    #[test]
    fn smash_occupied_square_never_falls_back_to_another_direction() {
        let mut game = shelter();
        game.mission.world = crate::tests::traps::with_tools("", 42, "t_floor", &[])
            .mission
            .world;
        let here = game.mission.world.player();
        let west = here.neighbor(Direction::West).unwrap();
        game.mission
            .world
            .spawn_monster(west, "mon_zombie")
            .unwrap();
        let mut table = Table::new(&game);
        table.press(Input::Char('X'), &mut game);
        table.press(Input::Char('h'), &mut game);
        assert_eq!(game.mode, Mode::Move);
        assert_eq!(game.mission.world.elapsed_moves(), 0);
        assert_eq!(game.mission.world.player(), here);
        assert!(game.commands().is_empty());
        assert!(game.notice.is_some());
    }

    /// Cancelling or choosing empty ground underfoot must never hit a
    /// default neighbor, expose construction controls or use a movement turn.
    #[test]
    fn smash_cancel_and_empty_square_keep_the_avatar_and_history_still() {
        let mut game = shelter();
        let mut table = Table::new(&game);
        let here = game.mission.world.player();
        for cmd in [
            Command::Press { key: Input::Esc },
            Command::Click {
                x: here.x,
                y: here.y,
                button: Button::Secondary,
            },
            Command::Press {
                key: Input::Char('5'),
            },
            Command::Press {
                key: Input::Char('.'),
            },
        ] {
            table.press(Input::Char('X'), &mut game);
            assert!(game.choosing_adjacent());
            table.done(cmd, &mut game);
            assert_eq!(game.mode, Mode::Move);
            assert_eq!(game.mission.world.elapsed_moves(), 0);
            assert_eq!(game.mission.world.player(), here);
            assert!(game.mission.homestead_report().is_none());
            assert!(game.commands().is_empty());
        }
        let Some(Notice::Kept(message)) = &game.notice else {
            panic!("no feedback for empty ground");
        };
        assert_eq!(
            message.text(Language::En),
            "There's nothing there to smash!"
        );
    }
}
