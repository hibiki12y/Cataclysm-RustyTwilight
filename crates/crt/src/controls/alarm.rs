//! The alarm clock in the wait and sleep menu, as BN offers it: before a sleep
//! it asks for 3 to 9 hours (`sleep`), and the wait menu can set an alarm for
//! later (`try_set_alarm`). Zero sets half an hour and X cancels.
//! Record half an hour as `~ah` so older `~a0` cancellations still replay.

use anyhow::{bail, ensure, Context, Result};
use crt_core::{Action, World, MOVES_PER_TURN};

use super::{KeyOrigin, Session};
use crate::{messages::Message, view::marks::Tone};

/// The key that opens and closes the hours.
pub(crate) const KEY: char = 'a';
pub(crate) const CANCEL: char = 'x';
const HALF_HOUR_RECORD: char = 'h';
const HOUR_MOVES: u32 = 3_600 * MOVES_PER_TURN;

/// The alarm clock can be set now.
pub(crate) fn offered(world: &World) -> bool {
    world.in_wave(crt_core::gates::UI_CLOCK_ALARM)
        && world.needs().is_some()
        && world.has_alarm_clock()
}

/// Sleep starts at three hours. Only the wait menu offers half an hour.
pub(crate) fn choices(sleeping: bool) -> std::ops::RangeInclusive<u8> {
    if sleeping {
        3..=9
    } else {
        0..=9
    }
}

/// Both the displayed ring time and the actual timer use this interval.
pub(crate) fn duration(choice: u8) -> u32 {
    if choice == 0 {
        HOUR_MOVES / 2
    } else {
        u32::from(choice) * HOUR_MOVES
    }
}

impl Session<'_> {
    pub(super) fn alarm_key(&mut self, key: char, origin: KeyOrigin) -> Result<()> {
        ensure!(!self.mission.phase.finished(), "cannot rest after death");
        ensure!(offered(&self.mission.world), "no alarm clock carried");
        let replay = matches!(origin, KeyOrigin::Replay);
        if key == CANCEL || replay && key == '0' {
            ensure!(!self.sleeping, "choose 3 to 9 hours");
            ensure!(self.mission.world.alarm_at().is_some(), "no alarm is set");
            self.cancel();
            self.mission.world.clear_alarm();
            self.alarm_setting(key);
            self.tell(Message::new(
                Tone::Plain,
                "알람을 끕니다.",
                "You cancel your alarm.",
            ));
            return Ok(());
        }
        let chosen = if replay && key == HALF_HOUR_RECORD {
            0
        } else {
            key.to_digit(10)
                .and_then(|n| u8::try_from(n).ok())
                .context("choose a time, A to go back or cancel with ~")?
        };
        if !choices(self.sleeping).contains(&chosen) {
            bail!("choose one of the listed times");
        }
        if self.sleeping {
            ensure!(!self.mission.world.is_riding(), "get off the mount first");
            self.mission.world.set_alarm(chosen)?;
            // BN tries to sleep until one turn past the alarm.
            let moves = u32::from(chosen) * HOUR_MOVES + MOVES_PER_TURN;
            self.act(key, Action::Sleep(moves));
            return Ok(());
        }
        self.mission
            .world
            .set_alarm_in(u64::from(duration(chosen)))?;
        self.cancel();
        self.alarm_setting(if chosen == 0 { HALF_HOUR_RECORD } else { key });
        self.tell(Message::new(
            Tone::Good,
            "알람을 설정합니다.",
            "You set your alarm.",
        ));
        Ok(())
    }

    /// Record a setting of the clock. It takes no time.
    fn alarm_setting(&mut self, key: char) {
        self.commands.truncate(self.committed);
        self.commands.extend(['~', KEY, key]);
        self.commit_setting();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        checkpoint,
        client::{
            tests::{assert_same, checkout, encode},
            Command,
        },
        compat,
        mission::{CampaignRules, Start},
        view::{Language, View},
    };
    use crt_core::Survivor;
    use unicode_width::UnicodeWidthStr;

    /// A new campaign, with an alarm clock in the bag when `clock` is true.
    fn game(clock: bool) -> Session<'static> {
        let (data, maps) = checkout();
        let start = Start {
            campaign: true,
            campaign_rules: CampaignRules::default(),
            seed: Some(42),
            survivor: Some(Survivor::new(data)),
            ..Default::default()
        };
        let mut game = Session::new(start.build(data, Some(maps)).unwrap());
        assert!(game.mission.world.in_wave(crt_core::gates::OPEN));
        if clock {
            let world = &mut game.mission.world;
            let kind = world.map().catalog().item_kind("smart_phone").unwrap();
            world.give_starting_item(kind).unwrap();
        }
        game
    }

    /// A BN survivor with a clock who can also start tired for the sleep test.
    fn imported(fatigue: i32) -> Session<'static> {
        let (data, maps) = checkout();
        let raw = serde_json::json!({"turn": 43200, "player": {"name": "Body",
            "str_max": 8, "dex_max": 8, "int_max": 8, "per_max": 8,
            "stamina": 8000, "fatigue": fatigue, "worn": [{"typeid": "wristwatch"}]}});
        let save = crt_core::BnSave::parse(&format!("# version 30\n{raw}"), data).unwrap();
        let start = Start {
            campaign: true,
            seed: Some(42),
            bn_import: Some(&save),
            ..Default::default()
        };
        // Keep the BN input on the mission so a checkpoint can rebuild it.
        let mut mission = start.prepare(data, Some(maps)).unwrap();
        let setup = compat::Options::default()
            .setup(data, None, Some(save))
            .unwrap();
        compat::activate(&mut mission, data, setup, &[]).unwrap();
        mission.activate_start().unwrap();
        Session::new(mission)
    }

    fn send(game: &mut Session, keys: &str) {
        for key in keys.chars() {
            game.key(key).unwrap();
        }
    }

    fn reload(game: &Session) -> Session<'static> {
        let (data, maps) = checkout();
        checkpoint::decode_with_maps(&encode(game), data, maps).unwrap()
    }

    /// The hours fit both screen sizes in both languages.
    fn check_frames(game: &Session, shown: [&str; 2]) {
        for (language, shown) in [Language::Ko, Language::En].into_iter().zip(shown) {
            for (cols, rows) in [(56, 21), (80, 24)] {
                let view = View {
                    language,
                    color: false,
                };
                let frame = view.frame(game, cols, rows);
                assert!(frame.lines().count() <= usize::from(rows), "{frame}");
                assert!(
                    frame.lines().all(|l| l.width() <= usize::from(cols)),
                    "{frame}"
                );
                assert!(frame.contains(shown), "{shown}\n{frame}");
            }
        }
    }

    /// The clickable rows and the action bar offer the same alarm choices.
    /// Back is a footer, so only the bar sends its key.
    fn check_choices(game: &Session, keys: &str) {
        for language in [Language::Ko, Language::En] {
            let actions: String = language
                .actions(game)
                .1
                .into_iter()
                .map(|(key, _)| key)
                .collect();
            assert_eq!(actions, format!("{keys}a"));
            let view = View {
                language,
                color: true,
            };
            let picks: Vec<_> = view
                .screen(game, 56, 21)
                .body
                .into_iter()
                .filter_map(|row| row.pick)
                .collect();
            let expected: Vec<_> = keys.chars().map(|key| Command::Key { key }).collect();
            assert_eq!(picks, expected);
        }
    }

    /// Without a clock the wait menu has no alarm, and `a` changes nothing.
    #[test]
    fn no_clock_no_alarm() {
        let mut game = game(false);
        send(&mut game, "~");
        assert!(game.key('a').is_err() || !game.alarm_menu);
        assert!(game.mission.world.alarm_at().is_none());
    }

    /// A wait with a set alarm stops on its second with a message. The setting
    /// survives a save and the history replays to the same game. It checks the
    /// whole path from the keys to the ring.
    #[test]
    fn an_alarm_for_later_ends_a_wait() {
        let start = || game(true);
        let mut game = start();
        send(&mut game, "~");
        check_frames(&game, ["A 알람", "A alarm"]);
        send(&mut game, "a");
        check_frames(&game, ["나중에 울릴 알람", "ALARM FOR LATER"]);
        let mut game = reload(&game);
        assert!(game.alarm_menu);
        send(&mut game, "1");
        let at = game.mission.world.alarm_at().expect("set");
        assert!(!game.alarm_menu);
        let mut game = reload(&game);
        assert_eq!(game.mission.world.alarm_at(), Some(at));
        // The longest wait is far past the alarm.
        send(&mut game, "~8");
        assert_eq!(game.mission.world.elapsed_moves(), at);
        assert!(game.mission.world.alarm_at().is_none());
        let english = View {
            language: Language::En,
            color: false,
        };
        let frame = english.frame(&game, 80, 24);
        assert!(frame.contains("Your alarm is going off."), "{frame}");
        let mut again = start();
        again.replay(&game.commands).unwrap();
        assert_same(&again, &game, &game.commands);
    }

    /// An imported BN survivor can set a half-hour alarm with zero for free.
    /// Repeating zero must replace the deadline, even after an hour was set.
    #[test]
    fn zero_sets_and_replaces_a_half_hour_alarm_in_an_import() {
        let mut game = imported(0);
        send(&mut game, "~a");
        check_frames(&game, ["30분 뒤", "in 30 minutes"]);
        check_choices(&game, "0123456789");
        assert!(game.key('x').is_err());
        assert!(game.key(HALF_HOUR_RECORD).is_err());
        send(&mut game, "0");
        assert_eq!(
            game.mission.world.until_alarm(),
            Some(u64::from(HOUR_MOVES / 2))
        );
        send(&mut game, "~a1~a");
        check_frames(&game, ["x   알람 끄기", "x   Cancel the alarm"]);
        check_choices(&game, "0123456789x");
        send(&mut game, "0");
        assert_eq!(
            game.mission.world.until_alarm(),
            Some(u64::from(HOUR_MOVES / 2))
        );
        assert_eq!(game.mission.world.elapsed_moves(), 0);
        let mut game = reload(&game);
        send(&mut game, "~3");
        assert_eq!(
            game.mission.world.elapsed_moves(),
            u64::from(HOUR_MOVES / 2)
        );
        assert!(game.mission.world.alarm_at().is_none());
        game.pick("interrupted", 1, '.').unwrap();
        let mut again = imported(0);
        again.replay(&game.commands).unwrap();
        assert_same(&again, &game, &game.commands);
    }

    /// Old saves used zero to cancel. Preserve those bytes when a player
    /// loads that history, uses the new keys, and replays the mixed log.
    #[test]
    fn old_cancellations_still_replay_alongside_new_settings() {
        let mut game = imported(0);
        game.replay("~a1~a0").unwrap();
        assert!(game.mission.world.alarm_at().is_none());
        assert_eq!(game.commands(), "~a1~a0");
        let mut game = reload(&game);
        send(&mut game, "~a0~ax");
        assert!(game.mission.world.alarm_at().is_none());
        assert_eq!(game.commands(), "~a1~a0~ah~ax");
        let mut again = imported(0);
        again.replay(&game.commands).unwrap();
        assert_same(&again, &game, &game.commands);
    }

    /// A character imported without a world still uses numbered sleep.
    /// Reject the new panel and its recorded choices on both older maps.
    #[test]
    fn imported_sleep_needs_a_world_not_just_a_character() {
        for mut old in [game(true), imported(0)] {
            assert!(old.open_panel("sleep").is_err());
            assert!(old.replay("{sleep:1:.}").is_err());
            assert!(old.commands().is_empty());
            assert_eq!(old.mission.world.elapsed_moves(), 0);
        }
    }

    /// A BN import still uses the numbered rest menu. An alarm during
    /// its one-hour wait must offer the same choice as a scenario.
    #[test]
    fn imported_wait_can_finish_after_an_alarm() {
        use crate::client::{tests::Table, Input};
        let mut game = imported(0);
        let mut table = Table::new(&game);
        for key in "~a0~2~3".chars() {
            table.press(Input::Char(key), &mut game);
        }
        assert_eq!(
            game.mission.world.elapsed_moves(),
            u64::from(HOUR_MOVES / 2)
        );
        assert_eq!(game.panel().expect("alarm question").id, "interrupted");
        let mut manager = reload(&game);
        table.press(Input::Char('m'), &mut manager);
        assert_eq!(manager.panel().unwrap().id, "distractions");
        table.press(Input::Enter, &mut manager);
        table.press(Input::Esc, &mut manager);
        assert_same(&manager, &reload(&manager), "imported manager");
        assert_same(
            &manager,
            &crate::controls::panels::tests::replayed(&manager),
            "imported manager",
        );

        let mut copy = reload(&game);
        table.press(Input::Char('n'), &mut copy);
        assert_eq!(
            copy.mission.world.elapsed_moves(),
            u64::from(HOUR_MOVES + HOUR_MOVES / 12)
        );
        assert!(copy.scenario_controls.interrupted.is_none());
        let mut again = imported(0);
        again.replay(copy.commands()).unwrap();
        assert_same(&again, &copy, "old menu, new answer");

        let mut old = imported(0);
        old.replay("~ah~2~3").unwrap();
        assert_eq!(old.mission.world.elapsed_moves(), u64::from(HOUR_MOVES / 2));
        assert!(old.scenario_controls.interrupted.is_none());
        assert!(old.panel().is_none());
    }

    /// An alarm cancelled from the menu does not ring.
    #[test]
    fn an_alarm_can_be_cancelled() {
        let mut game = game(true);
        send(&mut game, "~a2");
        send(&mut game, "~ax");
        assert!(game.mission.world.alarm_at().is_none());
    }

    /// `~za3` sets the alarm and tries to sleep. The sleeper wakes when it
    /// rings and the history replays to the same game.
    #[test]
    fn an_alarm_wakes_a_sleeper() {
        let mut game = imported(600);
        send(&mut game, "~za");
        check_frames(&game, ["알람 맞추고 자기", "SLEEP WITH AN ALARM"]);
        check_choices(&game, "3456789");
        for key in ['0', '1', '2', 'x'] {
            assert!(game.key(key).is_err());
        }
        let then = game.mission.world.elapsed_moves();
        send(&mut game, "3");
        let slept = game.mission.world.elapsed_moves() - then;
        assert_eq!(slept, u64::from(HOUR_MOVES) * 3, "woke at the alarm");
        assert!(game.mission.world.alarm_at().is_none());
        let english = View {
            language: Language::En,
            color: false,
        };
        let frame = english.frame(&game, 80, 24);
        assert!(frame.contains("Your alarm clock wakes you up."), "{frame}");
        let mut again = imported(600);
        again.replay(&game.commands).unwrap();
        assert_same(&again, &game, &game.commands);
    }
}
