//! The alarm clock in the wait and sleep menu, as BN offers it: before a sleep
//! it asks for 3 to 9 hours (`sleep`), and the wait menu can set an alarm for
//! later (`try_set_alarm`). `A` opens the hours and a digit chooses one.
//! The history keeps `~za5` for a sleep and `~a5` or `~a0` for the setting.

use anyhow::{bail, ensure, Context, Result};
use crt_core::{Action, World, MOVES_PER_TURN};

use super::Session;
use crate::{messages::Message, view::marks::Tone};

/// The key that opens and closes the hours.
pub(crate) const KEY: char = 'a';
const HOUR_MOVES: u32 = 3_600 * MOVES_PER_TURN;

/// The alarm clock can be set now.
pub(crate) fn offered(world: &World) -> bool {
    world.in_wave(crt_core::gates::UI_CLOCK_ALARM)
        && world.needs().is_some()
        && world.has_alarm_clock()
}

/// The hours that a sleep or a setting for later can choose.
pub(crate) fn hours(sleeping: bool) -> std::ops::RangeInclusive<u8> {
    if sleeping {
        3..=9
    } else {
        1..=9
    }
}

impl Session<'_> {
    pub(super) fn alarm_key(&mut self, key: char) -> Result<()> {
        ensure!(!self.mission.phase.finished(), "cannot rest after death");
        ensure!(offered(&self.mission.world), "no alarm clock carried");
        let chosen = key
            .to_digit(10)
            .and_then(|n| u8::try_from(n).ok())
            .context("choose the hours, A to go back or cancel with ~")?;
        if chosen == 0 {
            ensure!(!self.sleeping, "choose 3 to 9 hours");
            ensure!(self.mission.world.alarm_at().is_some(), "no alarm is set");
            self.cancel();
            self.mission.world.clear_alarm();
            self.alarm_setting(key);
            self.tell(Message::new(
                Tone::Plain,
                "알람을 껐습니다.",
                "You cancel your alarm.",
            ));
            return Ok(());
        }
        if !hours(self.sleeping).contains(&chosen) {
            bail!("choose one of the listed hours");
        }
        if self.sleeping {
            ensure!(!self.mission.world.is_riding(), "get off the mount first");
            self.mission.world.set_alarm(chosen)?;
            // BN tries to sleep until one turn past the alarm.
            let moves = u32::from(chosen) * HOUR_MOVES + MOVES_PER_TURN;
            self.act(key, Action::Sleep(moves));
            return Ok(());
        }
        self.mission.world.set_alarm(chosen)?;
        self.cancel();
        self.alarm_setting(key);
        self.tell(Message::new(
            Tone::Good,
            "알람을 맞췄습니다.",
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
        client::tests::{assert_same, checkout, encode},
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

    /// A tired survivor with an alarm clock, so that sleep comes at once.
    fn tired() -> Session<'static> {
        let (data, maps) = checkout();
        let raw = serde_json::json!({"turn": 43200, "player": {"name": "Body",
            "str_max": 8, "dex_max": 8, "int_max": 8, "per_max": 8,
            "stamina": 8000, "fatigue": 600}});
        let save = crt_core::BnSave::parse(&format!("# version 30\n{raw}"), data).unwrap();
        let start = Start {
            campaign: true,
            seed: Some(42),
            bn_import: Some(&save),
            ..Default::default()
        };
        let mut game = Session::new(start.build(data, Some(maps)).unwrap());
        let world = &mut game.mission.world;
        let kind = world.map().catalog().item_kind("smart_phone").unwrap();
        world.give_starting_item(kind).unwrap();
        game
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

    /// An alarm cancelled from the menu does not ring.
    #[test]
    fn an_alarm_can_be_cancelled() {
        let mut game = game(true);
        send(&mut game, "~a2");
        send(&mut game, "~a0");
        assert!(game.mission.world.alarm_at().is_none());
    }

    /// `~za3` sets the alarm and tries to sleep. The sleeper wakes when it
    /// rings and the history replays to the same game.
    #[test]
    fn an_alarm_wakes_a_sleeper() {
        let mut game = tired();
        send(&mut game, "~za");
        check_frames(&game, ["알람 맞추고 자기", "SLEEP WITH AN ALARM"]);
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
        let mut again = tired();
        again.replay(&game.commands).unwrap();
        assert_same(&again, &game, &game.commands);
    }
}
