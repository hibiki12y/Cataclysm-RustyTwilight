//! Longer waits use the normal simulation clock. Stop at the first
//! attack, detonation, injury or death instead of skipping over it.
//!
//! From wave 1 a survivor can also wait for something other than a time:
//! until the stamina is full or until the weather changes. As in BN, a new
//! enemy in sight ends these two waits, and so does one that comes close.

use anyhow::{ensure, Context, Result};
use crt_core::{BodyPart, MonsterAttitude, Outcome, PartHealth, Point, World, MOVES_PER_TURN};

use super::{Mode, Session};
use crate::mission::Phase;

/// BN offers these two waits as `w` and `W`. An arrow key means `w` here,
/// and arrows must not confirm anything. `#` also opens the weather screen.
const BREATH: char = '9';
const WEATHER: char = '#';

/// BN gives up on a survivor who has not recovered after 15 minutes.
const BREATH_LIMIT: u32 = 15 * 60 * MOVES_PER_TURN;
/// Weather has no arrival time. This is BN's "indefinitely long".
const WEATHER_LIMIT: u32 = i32::MAX as u32;
/// An enemy this near ends a wait even if it was already in sight.
const CLOSE: u16 = 5;

/// What a wait without a fixed time compares after each second.
struct Watch {
    /// The weather at the start, or none while catching breath.
    sky: Option<String>,
    enemies: usize,
    wounds: usize,
}

impl Watch {
    fn new(world: &World, key: char) -> Option<Self> {
        matches!(key, BREATH | WEATHER).then(|| Self {
            sky: world
                .weather()
                .filter(|_| key == WEATHER)
                .map(|w| w.id.clone()),
            enemies: enemies(world).count(),
            wounds: wounds(world),
        })
    }

    /// Whether the awaited moment has come or danger ends the wait early.
    fn ends(&mut self, world: &World) -> bool {
        let arrived = match &self.sky {
            Some(sky) => world.weather().is_some_and(|w| w.id != *sky),
            None => !winded(world),
        };
        let seen = enemies(world).count();
        let wounds = wounds(world);
        let danger = seen > self.enemies
            || wounds > self.wounds
            || enemies(world).any(|(p, attacks)| attacks && near(world.player(), p));
        (self.enemies, self.wounds) = (seen, wounds);
        arrived || danger
    }
}

/// Every enemy in sight, and whether it attacks or only follows.
fn enemies<'w>(world: &'w World) -> impl Iterator<Item = (Point, bool)> + 'w {
    let monsters = world.monsters().iter().filter_map(|m| {
        let mood = m.attitude(world.player());
        matches!(mood, MonsterAttitude::Attack | MonsterAttitude::Follow)
            .then_some((m.position, mood == MonsterAttitude::Attack))
    });
    let residents = world
        .npcs()
        .filter(|n| n.alive() && n.hostile && n.zone == world.active_zone())
        .map(|n| (n.position, true));
    monsters.chain(residents).filter(|&(p, _)| world.can_see(p))
}

fn near(a: Point, b: Point) -> bool {
    a.x.abs_diff(b.x).max(a.y.abs_diff(b.y)) <= CLOSE
}

/// Lost health already counts as damage. An infection or a new bleeding
/// wound can begin without any. An infection replaces its bite, so it
/// counts twice to be seen as news.
fn wounds(world: &World) -> usize {
    let count = |(_, p): (BodyPart, &PartHealth)| {
        [
            p.bleeding > 0,
            p.bitten || p.infected,
            p.infected,
            p.fractured,
        ]
        .into_iter()
        .filter(|&hurt| hurt)
        .count()
    };
    world.injuries().map_or(0, |i| i.parts().map(count).sum())
}

fn winded(world: &World) -> bool {
    world
        .survivor()
        .is_some_and(|s| s.stamina < world.stamina_max())
}

impl Session<'_> {
    /// Whether the wait menu has choices without a fixed time. Sleep has
    /// none, and campaigns from before wave 1 keep their eight choices.
    pub(crate) fn open_waits(&self) -> bool {
        !self.sleeping && self.mission.world.in_wave(1)
    }

    /// The longest time that a choice of the wait menu can take, or none if
    /// the menu does not offer it now.
    pub fn wait_moves(&self, key: char) -> Option<u32> {
        let game = &self.mission;
        let calendar = game.calendar()?;
        let now = game.world.elapsed_moves();
        let seconds = match key {
            '1' => 60,
            '2' => 300,
            '3' => 3600,
            '4' | '5' => return game.until_sun(key == '4'),
            '6' => return u32::try_from(calendar.next_tick(now, 86400)?.checked_sub(now)?).ok(),
            '7' => 86400,
            '8' => 28800,
            BREATH if self.open_waits() && winded(&game.world) => return Some(BREATH_LIMIT),
            WEATHER if self.open_waits() && game.world.weather().is_some() => {
                return Some(WEATHER_LIMIT)
            }
            _ => return None,
        };
        Some(seconds * MOVES_PER_TURN)
    }

    pub(super) fn rest_key(&mut self, key: char) -> Result<()> {
        if key == '~' {
            self.cancel();
            return Ok(());
        }
        if key == 'z' && self.mission.world.needs().is_some() {
            self.sleeping = !self.sleeping;
            return Ok(());
        }
        let moves = self
            .wait_moves(key)
            .context("choose one of the listed waits or cancel with ~")?;
        ensure!(!self.mission.phase.finished(), "cannot rest after death");
        if self.sleeping {
            self.act(key, crt_core::Action::Sleep(moves));
            return Ok(());
        }
        self.cancel();
        let game = &mut self.mission;
        game.clear_work_reports();
        let world = &mut game.world;
        let then = world.elapsed_moves();
        let end = then
            .checked_add(u64::from(moves))
            .context("world clock overflow")?;
        let mut watch = Watch::new(world, key);
        while world.elapsed_moves() < end && world.hp() > 0 {
            let now = world.elapsed_moves();
            let remaining = (end - now) as u32;
            let explosives = world.active_explosives().len();
            let mut step = remaining;
            // Fire or gas can hurt every second. The fields of rule wave 1
            // also move every second and can reach a clean square. Without
            // them recheck after each weather update, which moves the others.
            if world.weather().is_some() {
                let tick = if world.harmful_field(world.player()) || world.restless_fields() {
                    MOVES_PER_TURN
                } else {
                    60 * MOVES_PER_TURN
                };
                step = step.min(tick - (now % u64::from(tick)) as u32);
            }
            if watch.is_some()
                || world.oxygen().is_some()
                || !world.monsters().is_empty()
                || explosives != 0
                || world
                    .injuries()
                    .is_some_and(|i| i.parts().any(|(_, p)| p.bleeding > 0))
            {
                step = step.min(MOVES_PER_TURN - (now % u64::from(MOVES_PER_TURN)) as u32);
            }
            if let Some(fuse) = world
                .active_explosives()
                .iter()
                .map(|e| e.detonate_at)
                .min()
            {
                step = u64::from(step).min(fuse.saturating_sub(now).max(1)) as u32;
            }
            world.advance_time(step)?;
            if world.combat_report().is_some()
                || world.damage_taken() > 0
                || world.active_explosives().len() != explosives
                || watch.as_mut().is_some_and(|w| w.ends(world))
            {
                break;
            }
        }
        if world.hp() == 0 {
            game.phase = Phase::Dead;
        }
        game.last = Some((Outcome::Waited, world.elapsed_moves() - then));
        self.legacy_pickup = None;
        self.commands.truncate(self.committed);
        self.commands.extend(['~', key]);
        self.commit_commands();
        Ok(())
    }

    pub(super) fn begin_rest(&mut self) {
        if !self.mission.phase.finished() {
            self.mode = Mode::Rest;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        checkpoint,
        client::{
            self,
            tests::{assert_same, campaign, checkout, encode},
        },
        mission::{CampaignRules, InjuryStart, Start},
        view::{actions::ActionItem, snapshot::Snapshot, Language, View},
    };
    use crt_core::{FieldKind, Survivor, Wave};
    use unicode_width::UnicodeWidthStr;

    /// A new campaign whose survivor has already spent some stamina.
    fn start<'s>(stamina: u32) -> Start<'s> {
        Start {
            campaign: true,
            seed: Some(42),
            survivor: Some(Survivor {
                stamina,
                ..Survivor::new(&checkout().0)
            }),
            ..Default::default()
        }
    }

    fn open(start: Start) -> Session<'static> {
        let (data, maps) = checkout();
        Session::new(start.build(data, Some(maps)).unwrap())
    }

    fn reload(game: &Session) -> Session<'static> {
        let (data, maps) = checkout();
        checkpoint::decode_with_maps(&encode(game), data, maps).unwrap()
    }

    fn stamina(game: &Session) -> u32 {
        game.mission.world.survivor().unwrap().stamina
    }

    /// Start with 5,000 stamina missing. The wait has to end in the very
    /// second that fills the bar, and then leave the menu, because a rested
    /// survivor has nothing to wait for. Its key is refused without a trace.
    #[test]
    fn catching_breath_ends_with_a_full_bar() {
        let rules = checkout().0.stamina_rules();
        let mut game = open(start(rules.maximum - 5_000));
        assert_eq!(game.wait_moves(BREATH), Some(BREATH_LIMIT));
        game.replay("~9").unwrap();
        assert_eq!(stamina(&game), rules.maximum);
        let seconds = 5_000_u32.div_ceil(rules.regen);
        assert_eq!(
            game.mission.world.elapsed_moves(),
            u64::from(seconds * MOVES_PER_TURN)
        );
        assert_eq!(game.commands(), "~9");
        game.key('~').unwrap();
        assert_eq!(game.wait_moves(BREATH), None);
        assert!(game.wait_moves(WEATHER).is_some());
        let before = encode(&game);
        assert!(game.key(BREATH).is_err());
        assert!(encode(&game) == before);
    }

    /// Read the forecast minute by minute to find the first other kind of
    /// weather. The wait must stop at that instant, also when it starts in
    /// the middle of a second after a diagonal step.
    #[test]
    fn a_weather_wait_stops_at_the_change() {
        let (data, _) = checkout();
        for keys in ["", "y"] {
            let mut game = campaign(CampaignRules::default(), None);
            game.replay(keys).unwrap();
            let calendar = game.mission.calendar().unwrap();
            let now = game.mission.world.elapsed_moves();
            assert_eq!(now % u64::from(MOVES_PER_TURN) != 0, !keys.is_empty());
            let sky = |at| data.weather_at(calendar, 42, at).id;
            let minute = 60 * u64::from(MOVES_PER_TURN);
            let change = (now / minute + 1..)
                .map(|n| n * minute)
                .find(|&at| sky(at) != sky(now))
                .unwrap();
            game.replay("~#").unwrap();
            assert_eq!(game.mission.world.elapsed_moves(), change);
            assert_eq!(game.mission.world.weather().unwrap().id, sky(change));
        }
    }

    /// Smoke hurts before the bar is full or the weather changes, and so
    /// does an open wound. Both waits must stop at the first lost health.
    #[test]
    fn damage_and_wounds_end_both_waits() {
        let smoke = Start {
            hazard: Some((FieldKind::Smoke, 2)),
            ..start(0)
        };
        let cut = Start {
            injury_start: Some(InjuryStart {
                wound: Some("leg_l:cut:18".parse().unwrap()),
            }),
            ..start(0)
        };
        for start in [smoke, cut] {
            for key in [BREATH, WEATHER] {
                let mut game = open(start);
                let sky = game.mission.world.weather().unwrap().id.clone();
                game.replay(&format!("~{key}")).unwrap();
                let w = &game.mission.world;
                assert!(w.damage_taken() > 0 && w.hp() > 0);
                assert!(winded(w) && w.weather().unwrap().id == sky);
                assert!(w.elapsed_moves() < 120 * u64::from(MOVES_PER_TURN));
            }
        }
    }

    /// A bite turns into an infection six hours later without any damage at
    /// that moment. The wound count must still rise, so that a wait ends.
    #[test]
    fn an_infection_is_news_without_damage() {
        let mut game = open(start(0));
        let w = &mut game.mission.world;
        w.injure_with(BodyPart::LegL, 5, crt_core::InjuryKind::Bite)
            .unwrap();
        w.advance_time(6 * 3600 * MOVES_PER_TURN).unwrap();
        let bitten = wounds(w);
        assert!(bitten > 0);
        for _ in 0..5 {
            w.advance_time(MOVES_PER_TURN).unwrap();
            assert_eq!(w.damage_taken(), 0);
        }
        let leg = |(part, _): &(BodyPart, &PartHealth)| *part == BodyPart::LegL;
        assert!(w.injuries().unwrap().parts().find(leg).unwrap().1.infected);
        assert_eq!(wounds(w), bitten + 1);
    }

    /// Stand in the west doorway of the shelter. A zombie six squares away
    /// that was there before is no news, so the wait goes on until it comes
    /// close, and ends before the first blow. A new zombie is news at once,
    /// and one within five squares ends every wait.
    #[test]
    fn an_enemy_ends_both_waits_before_it_strikes() {
        for key in [BREATH, WEATHER] {
            let mut game = open(start(0));
            game.key('a').unwrap();
            let me = game.mission.world.player();
            let west = |squares| Point {
                x: me.x - squares,
                ..me
            };
            let mut fresh = game.mission.world.clone();
            let mut watch = Watch::new(&fresh, key).unwrap();
            assert!(!watch.ends(&fresh));
            fresh.spawn_monster(west(6), "mon_zombie").unwrap();
            assert!(watch.ends(&fresh));
            assert!(!watch.ends(&fresh));
            fresh.spawn_monster(west(5), "mon_zombie").unwrap();
            for _ in 0..2 {
                assert!(watch.ends(&fresh));
            }

            let w = &mut game.mission.world;
            w.spawn_monster(west(6), "mon_zombie").unwrap();
            let sky = w.weather().unwrap().id.clone();
            game.replay(&format!("~{key}")).unwrap();
            let w = &game.mission.world;
            let (outcome, waited) = game.mission.last.unwrap();
            assert_eq!(outcome, Outcome::Waited);
            assert!(waited > 0 && waited < u64::from(BREATH_LIMIT));
            assert!(winded(w) && w.weather().unwrap().id == sky);
            assert!(enemies(w).any(|(p, _)| near(me, p)));
            assert_eq!(w.damage_taken(), 0);
            assert!(w.combat_report().is_none());
        }
    }

    /// F1 and the buttons of the window have to offer every row of the wait
    /// menu, and nothing that the menu refuses. A rested survivor cannot catch
    /// breath, sleep has no waits for an event, and earlier campaigns have
    /// eight waits. Each entry must carry the words of its row.
    #[test]
    fn the_action_list_offers_every_wait() {
        let tired = open(start(0));
        let rested = open(start(checkout().0.stamina_rules().maximum));
        let mut asleep = open(start(0));
        asleep.sleeping = true;
        let old = open(Start {
            campaign_rules: CampaignRules::DeathBlasts,
            ..start(0)
        });
        for (mut game, waits) in [
            (tired, "123456789#"),
            (rested, "12345678#"),
            (asleep, "12345678"),
            (old, "12345678"),
        ] {
            let asleep = game.sleeping;
            game.key('~').unwrap();
            game.sleeping = asleep;
            for language in [Language::Ko, Language::En] {
                let list = language.choices(&game);
                let keys: String = list.iter().filter_map(|item| item.key).collect();
                assert_eq!(keys, format!("{waits}z"));
                let screen = Snapshot::new(&game, language).screen;
                let rows: Vec<_> = screen.body.iter().filter(|r| r.pick.is_some()).collect();
                assert_eq!(rows.len(), waits.len());
                for (row, ActionItem { label, pick, .. }) in rows.iter().zip(&list) {
                    assert_eq!(row.pick.as_ref(), Some(pick));
                    let words: String = row.line.iter().map(|s| s.text.as_str()).collect();
                    assert!(words.contains(label.as_str()), "{label}: {words}");
                }
            }
        }
    }

    /// Smoke interrupts a wait. Save there with the menu open, resume and
    /// wait again. Both games have to agree to the last byte, and the save
    /// that is written a second time has to load as well.
    #[test]
    fn an_interrupted_wait_continues_after_a_save() {
        for key in [BREATH, WEATHER] {
            let mut game = open(Start {
                hazard: Some((FieldKind::Smoke, 2)),
                ..start(0)
            });
            game.replay(&format!("~{key}~")).unwrap();
            let mut resumed = reload(&game);
            assert_eq!(resumed.mode, Mode::Rest);
            assert_same(&resumed, &game, key);
            for session in [&mut game, &mut resumed] {
                session.key(key).unwrap();
                session.key('a').unwrap();
            }
            assert_same(&resumed, &game, key);
            assert_same(&reload(&resumed), &game, key);
            assert_eq!(game.commands(), format!("~{key}~{key}a"));
        }
    }

    /// Campaigns from before wave 1 never see the two waits. Their menu has
    /// the old rows and heads, and the new keys change nothing, also after
    /// a save.
    #[test]
    fn earlier_campaigns_keep_their_eight_waits() {
        for rules in [
            CampaignRules::DeathBlasts,
            CampaignRules::Wave(Wave::of_release("0.207.0").unwrap()),
        ] {
            let mut game = open(Start {
                campaign_rules: rules,
                ..start(0)
            });
            game.key('~').unwrap();
            for mut game in [reload(&game), game] {
                let before = encode(&game);
                for key in [BREATH, WEATHER] {
                    assert_eq!(game.wait_moves(key), None);
                    assert!(game.key(key).is_err());
                }
                assert!(encode(&game) == before);
                each_screen(&game, |language, frame| {
                    let tr = |ko, en| language.text(ko, en);
                    assert!(frame.contains(tr("종료 시각", "Until")), "{frame}");
                    assert!(frame.contains(tr("1~8 대기 시작", "1–8 wait")), "{frame}");
                    assert!(
                        !frame.contains(tr("날씨 변화", "Weather change")),
                        "{frame}"
                    );
                });
            }
        }
    }

    fn each_screen(game: &Session, check: impl Fn(Language, &str)) {
        for language in [Language::Ko, Language::En] {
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
                check(language, &frame);
            }
        }
    }

    /// The longest menu has ten waits. In both languages and sizes every
    /// row and the last hint must be whole. Sleep has a fixed time only, so
    /// the switch hides the two waits and refuses their keys.
    #[test]
    fn all_ten_waits_fit_the_smallest_screen() {
        let mut game = open(start(0));
        game.key('~').unwrap();
        each_screen(&game, |language, frame| {
            let tr = |ko, en| language.text(ko, en);
            for key in "123456789#".chars() {
                let row = format!("  {key}   ");
                assert!(frame.lines().any(|l| l.starts_with(&row)), "{frame}");
            }
            for text in [
                tr(
                    "숨 고르기      최대 00:15:00",
                    "Catch breath   Up to 00:15:00",
                ),
                tr("날씨 변화      시각 미정", "Weather change No set time"),
                tr("Z 수면으로 전환", "Z switch to sleep"),
                tr("폭발 시 중단", "blasts end a wait"),
                tr("~ / Esc 취소", "~ / Esc back"),
                tr("Q 종료", "Q quit"),
            ] {
                assert!(frame.contains(text), "{text}: {frame}");
            }
        });
        game.key('z').unwrap();
        assert!(game.sleeping);
        each_screen(&game, |language, frame| {
            assert!(!frame.contains(language.text("숨 고르기", "Catch breath")));
            assert!(frame.contains(language.text("1~8 수면 시작", "1–8 sleep")));
        });
        assert!(game.key(BREATH).is_err() && game.key(WEATHER).is_err());
    }

    /// A front end without text needs only the JSON of the screen. Both rows
    /// must carry the command to send back, and the typed key must mean
    /// the same. An arrow key confirms nothing.
    #[test]
    fn both_waits_can_be_chosen_through_json() {
        let mut game = open(start(0));
        game.key('~').unwrap();
        let json = serde_json::to_value(Snapshot::new(&game, Language::En)).unwrap();
        let rows = json["screen"]["body"].as_array().unwrap();
        for key in [BREATH, WEATHER] {
            let pick = serde_json::json!({"cmd": "key", "key": key});
            assert_eq!(rows.iter().filter(|row| row["pick"] == pick).count(), 1);
            let typed = client::keys::translate(client::Input::Char(key), &game);
            assert_eq!(serde_json::to_value(typed).unwrap(), pick);
        }
        for arrow in [
            client::Input::Up,
            client::Input::Down,
            client::Input::Left,
            client::Input::Right,
        ] {
            if let Some(client::Command::Key { key }) = client::keys::translate(arrow, &game) {
                assert!(game.key(key).is_err());
            }
        }
        assert_eq!(game.mission.world.elapsed_moves(), 0);
    }
}
