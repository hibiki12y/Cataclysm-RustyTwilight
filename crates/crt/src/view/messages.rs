//! The messages of an action in both languages, and the list that shows
//! the past ones. The texts are those of the status lines, so a message
//! reads the same when it comes and in the list.
use crt_core::{AttackReport, AttackSource, Combatant, HitResult, Outcome, MOVES_PER_TURN};

use super::{marks::Tone, panels::ListPanel, panels::PanelRow, seconds, Language, View};
use crate::{
    controls::{messages::ERASE, Notice, PanelMenu, Session, VehicleInput},
    messages::Message,
    mission::Mission,
};

/// Wide enough for every text. A list row or its detail cuts it later.
const WIDE: u16 = 400;
/// The result of a longer action names its duration.
const LONG: u64 = 60 * MOVES_PER_TURN as u64;

/// The same text in both languages, or nothing.
fn both(tone: Tone, text: impl Fn(&View) -> Option<String>) -> Option<Message> {
    let [ko, en] = [Language::Ko, Language::En].map(|language| {
        text(&View {
            language,
            color: false,
        })
    });
    // Some lines begin with the key that opens their screen.
    let plain = |text: String| {
        let text = text.trim();
        let rest = ["$ ", "+> "].iter().find_map(|key| text.strip_prefix(key));
        rest.unwrap_or(text).to_owned()
    };
    Some(Message::new(tone, &plain(ko?), &plain(en?)))
}

/// What the last recorded action tells, in the order of the events. `passed`
/// says that it took time: only then the wounds and events are its own.
pub(crate) fn news(session: &Session, passed: bool) -> Vec<Message> {
    let game = &session.mission;
    let told = session.report.clone();
    // A front end reports a save itself, and no action causes it.
    let caused = |notice: &Notice| !matches!(notice, Notice::Saved | Notice::SaveFailed);
    let notice = session.notice.filter(caused).and_then(|_| {
        both(Tone::Plain, |view| {
            let frame = view.frame_content(session, WIDE, super::MIN_ROWS, false);
            frame.lines().nth(2).map(str::to_owned)
        })
    });
    let mut news: Vec<_> = told.into_iter().chain(notice).collect();
    if session.report.is_none() {
        news.extend(both(outcome_tone(game, passed), |view| {
            view.outcome(session, passed)
        }));
    }
    news.extend(reports(game));
    if passed {
        // Only the line of the outcome names lost health on its own.
        let lost = unexplained(game);
        if lost > 0 && (session.report.is_some() || game.last.is_none()) {
            news.extend(both(Tone::Danger, |view| {
                let who = view.language.text("피격", "You");
                Some(format!("{who} -{lost} HP"))
            }));
        }
        news.extend(events(game));
    }
    news
}

fn outcome_tone(game: &Mission, passed: bool) -> Tone {
    match game.last {
        Some(_) if passed && unexplained(game) > 0 => Tone::Danger,
        Some((Outcome::Hit | Outcome::Killed | Outcome::Bandaged, _)) => Tone::Good,
        Some((Outcome::Misfire | Outcome::GunModFailed(_), _)) => Tone::Danger,
        _ => Tone::Plain,
    }
}

/// Blows against the survivor in the last action.
fn blows<'a>(game: &'a Mission) -> impl Iterator<Item = &'a AttackReport> {
    let log = game.world.combat_report();
    let attacks = log.into_iter().flat_map(|log| &log.attacks);
    attacks.filter(|attack| attack.defender == Combatant::Player)
}

fn dealt(attack: &AttackReport) -> u16 {
    attack.damage.iter().map(|row| row.dealt).sum()
}

/// Lost health that no blow accounts for, for example in a fire.
fn unexplained(game: &Mission) -> u16 {
    let blows: u16 = blows(game).map(dealt).sum();
    game.world.damage_taken().saturating_sub(blows)
}

/// The reports of crafts, conversations, vehicles and other work.
fn reports(game: &Mission) -> Vec<Message> {
    type Line = fn(&View, &Mission, usize) -> Option<String>;
    let campaign = game.campaign.as_ref();
    let work: [(bool, Line); 6] = [
        // A drive is only told when something happened on the way.
        (
            game.vehicle_report().is_some_and(|report| {
                report.input != VehicleInput::Drive
                    || report.collision
                    || report.produced > 0
                    || game.world.wheel_hit().is_some()
            }),
            View::vehicle_feedback,
        ),
        (true, View::community_feedback),
        // Without a report these two show conditions and advice.
        (
            campaign.is_some_and(|c| c.powers_report.is_some()),
            View::powers_feedback,
        ),
        (
            campaign.is_some_and(|c| c.tactics_report.is_some()),
            View::tactics_feedback,
        ),
        (true, View::homestead_feedback),
        (true, View::craft_feedback),
    ];
    work.into_iter()
        .filter(|(told, _)| *told)
        .filter_map(|(_, line)| both(Tone::Plain, |view| line(view, game, WIDE.into())))
        .collect()
}

/// What the world did during the action.
fn events(game: &Mission) -> Vec<Message> {
    let world = &game.world;
    let width = usize::from(WIDE);
    let mut news = Vec::new();
    news.extend(both(Tone::Warn, |view| view.trap_feedback(game, width)));
    news.extend(both(Tone::Danger, |view| {
        let fall = world.last_mount_fall()?;
        let text = view
            .language
            .text("놀란 탈것에서 낙마", "Thrown by a spooked mount");
        Some(format!("{text}  -{} HP", fall.damage))
    }));
    news.extend(blows(game).filter_map(|attack| {
        let tone = if dealt(attack) > 0 {
            Tone::Danger
        } else {
            Tone::Plain
        };
        both(tone, |view| Some(view.blow(game, attack)))
    }));
    let armor = world.combat_report().map(|log| &log.armor_damage);
    news.extend(
        armor
            .into_iter()
            .flatten()
            .filter(|event| event.destroyed)
            .filter_map(|event| {
                both(Tone::Danger, |view| {
                    let text = view.language.text("방어구 파괴", "Armor destroyed");
                    Some(format!("{text}  {}", view.item(game, event.item).1))
                })
            }),
    );
    if let Some(wear) = world.last_weapon_wear() {
        let tone = if wear.destroyed {
            Tone::Danger
        } else {
            Tone::Warn
        };
        news.extend(both(tone, |view| {
            let text = if wear.destroyed {
                view.language.text("무기 파괴", "Weapon broken")
            } else {
                view.language.text("무기 손상", "Weapon damaged")
            };
            Some(format!("{text}  {}", view.item(game, wear.kind).1))
        }));
    }
    news.extend(world.last_rust().iter().filter_map(|&id| {
        let item = world.instance(id)?;
        both(Tone::Warn, |view| {
            let text = view.language.text("바닷물 부식", "Salt water corrosion");
            Some(format!("{text}  {}", view.item(game, item.kind).1))
        })
    }));
    let blast = world
        .ranged_report()
        .filter(|shot| shot.pellets == 0 && shot.explosion_radius > 0);
    news.extend(blast.and_then(|_| both(Tone::Danger, |view| view.impact_line(game, WIDE))));
    news.extend(both(Tone::Plain, |view| view.storm_line(game, WIDE)));
    news
}

impl View {
    /// The status line of the last action without what the list shows in
    /// other places. Steps and short waits say nothing on their own.
    fn outcome(&self, session: &Session, passed: bool) -> Option<String> {
        let tr = |ko, en| self.language.text(ko, en);
        let game = &session.mission;
        let (outcome, cost) = game.last?;
        if game.phase.finished() && game.world.injuries().is_none() {
            // The line then only counts the time of the whole game.
            return None;
        }
        let mut text = self.message(session, WIDE);
        let mut without = |end: String| {
            if text.ends_with(&end) {
                text.truncate(text.len() - end.len());
            }
        };
        if cost < LONG {
            without(format!("  {} s", seconds(cost)));
            if unexplained(game) == 0 || !passed {
                without(format!(
                    "  {} {}",
                    tr("막음", "Block"),
                    game.world.blocked_damage()
                ));
                without(format!(
                    "  {} -{} HP",
                    tr("피격", "You"),
                    game.world.damage_taken()
                ));
            }
        }
        let quiet = match outcome {
            Outcome::Moved => tr("이동", "Moved"),
            Outcome::Waited => tr("잠시 기다렸습니다.", "Waited."),
            _ => return Some(text),
        };
        (text != quiet).then_some(text)
    }

    /// One blow against the survivor. The attacker has a name only while one
    /// of its kind is in sight.
    fn blow(&self, game: &Mission, attack: &AttackReport) -> String {
        let tr = |ko, en| self.language.text(ko, en);
        let mut text = match attack.result {
            HitResult::Dodge => tr("내 회피", "You dodged"),
            HitResult::Miss => tr("적 빗나감", "Enemy missed"),
            HitResult::Hit => tr("피격", "Hit taken"),
            HitResult::Critical => tr("치명타 피격", "Critical taken"),
        }
        .to_owned();
        if let Some(part) = attack.part {
            text.push_str(&format!("  {}", self.language.body_part(part)));
        }
        let lost = dealt(attack);
        if lost > 0 {
            text.push_str(&format!("  -{lost} HP"));
        }
        if let Some(block) = &attack.block {
            text.push_str(&format!("  {} {}", tr("막음", "Block"), block.prevented));
        }
        let who = match attack.source {
            AttackSource::Blast => Some(tr("폭발", "Blast")),
            AttackSource::Trap => Some(tr("함정", "Trap")),
            _ => {
                let mut near = game.world.monsters().iter();
                let seen = near.any(|monster| {
                    matches!(&attack.attacker, Combatant::Monster(id) if monster.kind.id() == id)
                        && game.world.can_see(monster.position)
                });
                seen.then(|| self.actor(game, &attack.attacker))
            }
        };
        if let Some(who) = who {
            text.push_str(&format!("  {who}"));
        }
        text
    }
}

/// The search finds a kind of message by these words.
fn kind(tone: Tone, language: Language) -> &'static str {
    match tone {
        Tone::Plain => language.text("일반", "neutral"),
        Tone::Good => language.text("좋음", "good"),
        Tone::Warn => language.text("주의", "warning"),
        Tone::Danger => language.text("위험", "bad"),
        Tone::Muted => language.text("안내", "info"),
    }
}

/// The time of a message for its row and for the detail of the row.
fn time(game: &Mission, at: u64, language: Language) -> [String; 2] {
    let (Some(calendar), Some(now)) = (game.calendar(), game.clock()) else {
        let turns = at / u64::from(MOVES_PER_TURN);
        let text = format!("{}:{:02}", turns / 60, turns % 60);
        let label = language.text("경과", "Elapsed");
        return [text.clone(), format!("{label} {text}")];
    };
    let then = calendar.at(at);
    let mut text = format!("{:02}:{:02}", then.hour, then.minute);
    if then.days != now.days {
        text = format!("{}{} {text}", then.day, language.text("일", "d"));
    }
    let view = View {
        language,
        color: false,
    };
    let date = view.clock_title(then, false, "", WIDE);
    [text, date.trim().to_owned()]
}

/// Past messages with the newest on top.
pub(crate) fn list(session: &Session, _: &PanelMenu, language: Language) -> ListPanel {
    let tr = |ko, en| language.text(ko, en);
    let game = &session.mission;
    let mut list = ListPanel::new("messages", tr("메시지 기록", "Message log"));
    list.rows = session
        .history
        .rows()
        .map(|(id, entry)| {
            let [time, date] = time(game, entry.at, language);
            let text = entry.message.text(language);
            let count = if entry.count > 1 {
                format!("×{}", entry.count)
            } else {
                String::new()
            };
            let kind = kind(entry.message.tone(), language);
            let mut row = PanelRow::new(id, [time, text.to_owned(), count]);
            row.detail = format!("{date}  {kind}  {text}");
            row
        })
        .collect();
    if list.rows.is_empty() {
        list.title = tr("메시지 기록이 비었습니다.", "The message log is empty.").into();
    } else if !game.phase.finished() {
        list.action(ERASE, tr("모두 지우기", "Erase all"));
    }
    list
}
