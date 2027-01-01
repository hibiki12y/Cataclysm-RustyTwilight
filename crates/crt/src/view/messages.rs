//! The messages of an action in both languages, and the list that shows
//! the past ones. The texts are those of the status lines, so a message
//! reads the same when it comes and in the list.
use crt_core::{
    character::SkillGain,
    community::{Deed, ResidentDeed},
    AttackReport, AttackSource, Combatant, DropNote, HitResult, Item, Outcome, SpecialAttack,
    World, MOVES_PER_TURN,
};

use super::{marks::Tone, panels::ListPanel, panels::PanelRow, seconds, Language, Place, View};
use crate::{
    controls::{
        extraction, messages::ERASE, HomesteadInput, HomesteadReport, Notice, PanelMenu, Session,
    },
    messages::Message,
    mission::Mission,
    translate::Tongue,
};

/// Wide enough for every text. A list row or its detail cuts it later.
pub(super) const WIDE: u16 = 400;
/// The result of a longer action names its duration.
const LONG: u64 = 60 * MOVES_PER_TURN as u64;

/// The same text in both languages, or nothing. The Korean one has the names
/// of BN, as the windows do.
pub(crate) fn both(tone: Tone, text: impl Fn(&View) -> Option<String>) -> Option<Message> {
    let [ko, en] = [Tongue::message_korean(), Language::En].map(|language| {
        text(&View {
            language,
            color: false,
        })
    });
    Some(Message::new(tone, ko?.trim(), en?.trim()))
}

/// BN `drop_on_map` for things that tumble down. BN drops them in the first
/// turn, and here they lie there from the start.
pub(crate) fn tumbled(game: &Mission) -> Option<Message> {
    let world = &game.world;
    let ids = game.tumbled().iter();
    let fallen: Vec<_> = ids.filter_map(|&id| world.instance(id)).collect();
    let first = fallen.first()?;
    let cell = world.map().at(first.position?)?;
    let one_type = fallen.iter().all(|it| it.kind == first.kind);
    let count: u64 = fallen.iter().map(|it| u64::from(it.count)).sum();
    both(Tone::Danger, |view| {
        let ground = view.ground_name(cell.furniture.unwrap_or(cell.terrain));
        let tr = |ko: String, en: String| Some(view.language.text(&ko, &en).to_owned());
        if !one_type {
            return tr(
                format!("몇몇 물품이 {ground}(으)로 굴러떨어졌습니다."),
                format!("Some items tumble to the {ground}."),
            );
        }
        let name = view.language.counted_item(world, first.kind, count);
        let verb = if count == 1 { "tumbles" } else { "tumble" };
        tr(
            format!("{name}(이)가 {ground}(으)로 굴러떨어졌습니다."),
            format!("Your {name} {verb} to the {ground}."),
        )
    })
}

/// The action result uses its end time. Combat during a long action can
/// contribute lines from several earlier turns.
#[derive(Debug)]
pub(crate) struct ActionNews {
    end: u64,
    pub(crate) lines: Vec<(u64, Message)>,
}

impl ActionNews {
    fn extend(&mut self, lines: impl IntoIterator<Item = Message>) {
        self.extend_at(self.end, lines);
    }

    fn extend_at(&mut self, at: u64, lines: impl IntoIterator<Item = Message>) {
        self.lines.extend(lines.into_iter().map(|line| (at, line)));
    }

    #[cfg(test)]
    pub(crate) fn iter(&self) -> impl Iterator<Item = &Message> {
        self.lines.iter().map(|(_, line)| line)
    }
}

/// What the last recorded action tells, in the order of the events. `passed`
/// says that it took time: only then the wounds and events are its own.
/// `fresh` says the same of the result and the reports.
pub(crate) fn news(session: &Session, passed: bool, fresh: bool) -> ActionNews {
    let game = &session.mission;
    // A death can end an action before its time passes. Nothing comes after
    // it, so its wounds are still news.
    let passed = passed || fresh && game.world.hp() == 0;
    let told = session.report.clone();
    // A front end reports a save itself, and no action causes it. The words
    // that a save kept are already in the history.
    let caused =
        |notice: &&Notice| !matches!(notice, Notice::Saved | Notice::SaveFailed | Notice::Kept(_));
    let notice = session.notice.as_ref().filter(caused).and_then(|notice| {
        let words = |view: &View| match notice {
            Notice::AnimalWork(report) => view.animal_work_feedback(*report, Place::Log),
            _ => view.notice(game, notice),
        };
        let (tone, _) = words(&View {
            language: Language::En,
            color: false,
        });
        both(tone, |view| Some(words(view).1))
    });
    let mut news = ActionNews {
        end: game.world.elapsed_moves(),
        lines: Vec::new(),
    };
    news.extend(told.into_iter().chain(notice));
    if fresh && session.report.is_none() {
        news.extend(pickups(game));
        news.extend(both(outcome_tone(game, passed), |view| {
            view.outcome(session, passed)
        }));
    }
    if fresh {
        news.extend(struck(game));
        news.extend(reports(game));
    }
    // A trap that goes off while another is laid ends that work at once.
    let laid = |r: &HomesteadReport| r.input == HomesteadInput::Deploy && !r.completed;
    if !passed && fresh && game.homestead_report().is_some_and(laid) {
        news.extend(both(Tone::Warn, |view| {
            view.trap_feedback(game, Place::Log)
        }));
    }
    if passed {
        // Only the line of the outcome names lost health on its own.
        let lost = unexplained(game);
        let apart = !fresh || session.report.is_some() || game.last.is_none();
        if lost > 0 && (apart || itemized(game)) {
            news.extend(both(Tone::Danger, |view| {
                let who = if bleeding(game) {
                    view.language.text("출혈", "Bleeding")
                } else if game.world.environmental_harm() == Some(crt_core::EnvironmentalHarm::Cold)
                {
                    view.language.text("저체온증", "Hypothermia")
                } else if game.world.environmental_harm()
                    == Some(crt_core::EnvironmentalHarm::Drowning)
                {
                    view.language.text("익사", "Drowning")
                } else {
                    view.language.text("피격", "You")
                };
                Some(format!("{who} -{lost} HP"))
            }));
        }
        events(session, &mut news);
        let heard = game.world.device_notes().iter();
        news.extend(heard.map(|note| super::devices::heard(&game.world, note)));
    }
    if passed || fresh {
        news.extend(super::transfer::haul_news(&game.world));
    }
    if (passed || fresh) && game.world.hp() == 0 {
        news.extend(both(Tone::Danger, |view| {
            Some(view.language.text("당신은 죽었습니다.", "You died.").into())
        }));
    }
    news
}

/// The words of BN's `show_pickup_message`.
pub(super) fn picked_up(language: Language, world: &World, item: Item, count: u32) -> String {
    let name = language.counted_item(world, item, count.into());
    if language.korean() {
        format!("획득: {count}개 {name}")
    } else {
        format!("You pick up: {count} {name}")
    }
}

/// `show_pickup_message`: a line for each stack that the last action took.
fn pickups(game: &Mission) -> Vec<Message> {
    let taken = matches!(game.last, Some((Outcome::Moved | Outcome::PickedUp(_), _)));
    let stacks = game.world.last_pickups().iter().filter(|_| taken);
    let line = |&(item, count): &(Item, u32)| {
        both(Tone::Plain, |view| {
            Some(picked_up(view.language, &game.world, item, count))
        })
    };
    stacks.filter_map(line).collect()
}

fn outcome_tone(game: &Mission, passed: bool) -> Tone {
    match game.last {
        Some(_) if passed && unexplained(game) > 0 && !itemized(game) => Tone::Danger,
        Some((Outcome::Hit | Outcome::Killed | Outcome::Bandaged, _)) => Tone::Good,
        Some((Outcome::Misfire | Outcome::GunModFailed(_), _)) => Tone::Danger,
        _ => Tone::Plain,
    }
}

/// A monster of this kind is in sight.
fn in_sight(game: &Mission, who: &Combatant) -> bool {
    let mut near = game.world.monsters().iter();
    near.any(|monster| {
        matches!(who, Combatant::Monster(id) if monster.kind.id() == id)
            && game.world.can_see_monster(monster)
    })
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

/// The loss that no blow accounts for comes from a wound that bleeds. Debris,
/// a trap or a fall in the same action could be the cause as well.
fn bleeding(game: &Mission) -> bool {
    let injuries = game.world.injuries();
    let buried = game.world.last_collapse().is_some_and(|c| c.buried);
    let struck = buried || game.world.trap_event().is_some();
    !struck
        && game.world.last_mount_fall().is_none()
        && game.world.environmental_harm().is_none()
        && injuries.is_some_and(|i| i.parts().any(|(_, part)| part.bleeding > 0))
}

/// Whether the log names the lost health apart, blow by blow or as bleeding.
/// The line of the action must not count it a second time then.
fn itemized(game: &Mission) -> bool {
    blows(game).next().is_some()
        || unexplained(game) > 0
            && (bleeding(game)
                || game.world.environmental_harm() == Some(crt_core::EnvironmentalHarm::Drowning))
}

/// The sound of a blow and a tile that it can never break, one message each.
fn struck(game: &Mission) -> Vec<Message> {
    let lines = |language| {
        View {
            language,
            color: false,
        }
        .struck(game)
    };
    let pairs = lines(Tongue::message_korean())
        .into_iter()
        .zip(lines(Language::En));
    pairs
        .map(|((tone, ko), (_, en))| Message::new(tone, &ko, &en))
        .collect()
}

/// The reports of crafts, conversations, vehicles and other work.
fn reports(game: &Mission) -> Vec<Message> {
    type Line = fn(&View, &Mission, Place) -> Option<String>;
    let lines: [Line; 6] = [
        View::vehicle_feedback,
        View::community_feedback,
        View::powers_feedback,
        View::tactics_feedback,
        View::homestead_feedback,
        View::craft_feedback,
    ];
    let texts = lines.into_iter();
    texts
        .filter_map(|line| both(Tone::Plain, |view| line(view, game, Place::Log)))
        .collect()
}

/// What the world did during the action.
fn events(session: &Session, news: &mut ActionNews) {
    let game = &session.mission;
    let world = &game.world;
    let spotted = world.spotted_traps();
    if spotted.is_empty() {
        news.extend(both(Tone::Warn, |view| {
            view.trap_feedback(game, Place::Log)
        }));
    } else {
        for event in spotted {
            news.extend(both(Tone::Warn, |view| {
                view.trap_event_feedback(game, event, Place::Log)
            }));
        }
        if world
            .trap_event()
            .is_some_and(|e| e.outcome != crt_core::TrapOutcome::Spotted)
        {
            news.extend(both(Tone::Warn, |view| {
                view.trap_feedback(game, Place::Log)
            }));
        }
    }
    news.extend(both(Tone::Danger, |view| {
        let fall = world.last_mount_fall()?;
        let text = view
            .language
            .text("놀란 탈것에서 낙마", "Thrown by a spooked mount");
        Some(format!("{text}  -{} HP", fall.damage))
    }));
    // Both languages have the same number of lines.
    let fallen = View {
        language: Language::En,
        color: false,
    }
    .collapse_news(game)
    .len();
    news.extend((0..fallen).filter_map(|i| {
        both(Tone::Danger, |view| {
            view.collapse_news(game).get(i).map(|&text| text.to_owned())
        })
    }));
    news.extend(both(Tone::Warn, |view| {
        view.rising_line(game).map(str::to_owned)
    }));
    news.extend_at(
        world.last_special_attack_at().unwrap_or(news.end),
        both(Tone::Warn, |view| view.special_attack(game)),
    );
    news.extend(world.resident_deeds().iter().filter_map(|deed| {
        let tone = match deed.act {
            Deed::Treats { .. } | Deed::Coming { .. } => Tone::Good,
            _ => Tone::Plain,
        };
        both(tone, |view| view.resident_deed(game, deed))
    }));
    // The blast comes before the blows that it deals.
    let blast = world
        .ranged_report()
        .filter(|shot| shot.pellets == 0 && shot.explosion_radius > 0);
    news.extend(super::bombs::news(game));
    let since = session.action_start() / u64::from(crt_core::MOVES_PER_TURN);
    news.extend(super::names::went_out(game, since));
    news.extend(blast.and_then(|_| both(Tone::Danger, |view| view.impact_line(game, WIDE))));
    let gains = world.training().into_iter().flat_map(|t| t.skill_gains());
    news.extend(gains.flat_map(skill_gain));
    // A blow may hit a resident and the next one the survivor. Walk the
    // original report once so that events on the same turn stay in order.
    let mut deaths = Vec::new();
    for (at, attack) in world.timed_attacks() {
        if attack.defender == Combatant::Player {
            // A blast has one line for all parts of the body.
            if attack.source == AttackSource::Blast && !attack.damage.is_empty() {
                continue;
            }
            let tone = if dealt(attack) > 0 {
                Tone::Danger
            } else {
                Tone::Plain
            };
            news.extend_at(at, both(tone, |view| Some(view.blow(game, attack))));
            continue;
        }
        let Combatant::Resident(id) = attack.defender else {
            continue;
        };
        if !world.residents_hunted() || !matches!(attack.attacker, Combatant::Monster(_)) {
            continue;
        }
        let Some(npc) = world
            .npc(id)
            .filter(|n| n.zone == world.active_zone() && world.can_see(n.position))
        else {
            continue;
        };
        let lost = dealt(attack);
        if lost > 0 {
            news.extend_at(
                at,
                both(Tone::Warn, |view| {
                    let who = view.actor(game, &attack.defender);
                    let tail = if attack.unseen_attacker {
                        String::new()
                    } else {
                        format!("  {}", view.attacker(game, attack))
                    };
                    let hit = view.language.text("피격", "was hit");
                    Some(format!("{who} {hit}  -{lost} HP{tail}"))
                }),
            );
        }
        if !npc.alive() {
            // The final state alone must not put the death at the first hit.
            if let Some((_, last)) = deaths.iter_mut().find(|(who, _)| *who == id) {
                *last = at;
            } else {
                deaths.push((id, at));
            }
        }
    }
    for (id, at) in deaths {
        let resident = Combatant::Resident(id);
        news.extend_at(
            at,
            both(Tone::Danger, |view| {
                let who = view.actor(game, &resident);
                let label = view.language.text("사망", "died");
                Some(format!("{who} {label}"))
            }),
        );
    }
    news.lines.extend(vehicle_blows(game));
    news.extend(world.last_shoves().iter().filter_map(|(monster, id)| {
        let who = Combatant::Monster(monster.clone());
        let vehicle = Combatant::Vehicle(*id);
        both(Tone::Warn, |view| {
            let text = view.language.text("차량 밀림", "Vehicle shoved");
            let (who, what) = (view.actor(game, &who), view.actor(game, &vehicle));
            Some(format!("{text}  {who} → {what}"))
        })
    }));
    news.extend_at(
        world.last_counter_at().unwrap_or(news.end),
        world.last_counter().and_then(|counter| {
            both(Tone::Good, |view| {
                let text = view.language.text("반격", "Counter");
                Some(format!("{text}  {}", counter.id))
            })
        }),
    );
    for (at, event) in world
        .timed_armor_damage()
        .filter(|(_, event)| event.destroyed)
    {
        news.extend_at(
            at,
            both(Tone::Danger, |view| {
                let text = view.language.text("방어구 파괴", "Armor destroyed");
                Some(format!("{text}  {}", view.item(game, event.item).1))
            }),
        );
    }
    if let Some(note) = world.shield_note() {
        news.extend(both(Tone::Warn, |view| {
            let (ko, en) = match note {
                crt_core::ShieldNote::Interrupted => (
                    "방어막이 방해받아 ADS가 꺼짐",
                    "ADS is interrupted and powers down",
                ),
                crt_core::ShieldNote::Depleted => (
                    "방어막이 지직거리며 ADS가 꺼짐",
                    "Forcefield crackles; the ADS powers down",
                ),
                crt_core::ShieldNote::Shorted => (
                    "방어막이 깨지며 역류로 ADS가 합선됨",
                    "Forcefield shatters; feedback shorts the ADS",
                ),
            };
            Some(view.language.text(ko, en).into())
        }));
    }
    if let Some(wear) = world.last_weapon_wear() {
        let tone = if wear.destroyed {
            Tone::Danger
        } else {
            Tone::Warn
        };
        news.extend(both(tone, |view| {
            if let Some(text) = view.broken_parts(game) {
                return Some(text);
            }
            let text = if wear.destroyed {
                view.language.text("무기 파괴", "Weapon broken")
            } else if game
                .world
                .weapon_condition(wear.id)
                .is_some_and(|c| c.damage == 0 && c.max_damage > 0)
            {
                view.language
                    .text("보강이 벗겨짐", "Reinforcement worn off")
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
    news.extend(both(Tone::Danger, |view| {
        view.timed_event_line(session, WIDE)
    }));
    news.extend(both(Tone::Plain, |view| {
        let [line, _] = view.storm_news(session)?;
        Some(line)
    }));
    news.extend(both(Tone::Warn, |view| {
        extraction::news(session, view.language).map(str::to_owned)
    }));
}

/// One line for each monster kind and vehicle that it damaged where the
/// survivor saw it, with the health lost in the whole action. An unseen
/// monster is only heard.
fn vehicle_blows<'a>(game: &'a Mission<'_>) -> impl Iterator<Item = (u64, Message)> + 'a {
    let mut pairs: Vec<(&Combatant, &Combatant, u16, u64)> = Vec::new();
    for (at, attack) in game.world.timed_attacks() {
        let monster = matches!(attack.attacker, Combatant::Monster(_));
        let vehicle = matches!(attack.defender, Combatant::Vehicle(_));
        if !monster || !vehicle || attack.unseen_attacker || dealt(attack) == 0 {
            continue;
        }
        let pair = pairs
            .iter_mut()
            .find(|(who, what, _, _)| (*who, *what) == (&attack.attacker, &attack.defender));
        match pair {
            Some((_, _, sum, last)) => {
                *sum = sum.saturating_add(dealt(attack));
                *last = at;
            }
            None => pairs.push((&attack.attacker, &attack.defender, dealt(attack), at)),
        }
    }
    pairs.into_iter().filter_map(move |(who, what, sum, at)| {
        both(Tone::Warn, |view| {
            let text = view.language.text("차량 파손", "Vehicle hit");
            let (who, what) = (view.actor(game, who), view.actor(game, what));
            Some(format!("{text}  {who} → {what}  -{sum}"))
        })
        .map(|message| (at, message))
    })
}

/// BN's two notices of a level that practice gave.
fn skill_gain(gain: &SkillGain) -> impl Iterator<Item = Message> + '_ {
    let level = gain.level;
    let up = both(Tone::Good, |view| {
        let name = view.language.skill(&gain.skill);
        Some(if view.language.korean() {
            format!("{name} 기술 레벨이 {level}(으)로 올랐습니다!")
        } else {
            format!("Your skill in {name} has increased to {level}!")
        })
    });
    let trivial = gain.trivial.then(|| {
        both(Tone::Muted, |view| {
            let name = view.language.skill(&gain.skill);
            Some(if view.language.korean() {
                format!("이 수준의 {name} 연습은 이제 너무 쉽습니다.")
            } else {
                format!("You feel that {name} tasks of this level are becoming trivial.")
            })
        })
    });
    up.into_iter().chain(trivial.flatten())
}

impl View {
    /// The sentences of `reload_finish`, `Character::wear_item` and
    /// `Character::takeoff`. The small missions keep their own short words.
    pub(crate) fn gear_sentence(&self, game: &Mission, outcome: Outcome) -> Option<String> {
        if !game.scenario_world() {
            return None;
        }
        let world = &game.world;
        let name = |item| self.language.item_name_of(world, item);
        let (ko, en, names) = match outcome {
            Outcome::Worn(item) => (
                "%s(을)를 착용합니다.",
                "You put on your %s.",
                vec![name(item)],
            ),
            Outcome::Removed(item) => (
                "%s(을)를 벗습니다.",
                "You take off your %s.",
                vec![name(item)],
            ),
            Outcome::Reloaded => {
                let gun = world.wielded_ranged()?;
                let one = world
                    .item_definition(gun.weapon)
                    .is_some_and(|def| def.flags.contains("RELOAD_ONE"));
                match gun.ammo.filter(|_| one) {
                    Some(ammo) => (
                        "%1$s에 %2$s(을)를 한 발 장전했습니다.",
                        "You insert one %2$s into the %1$s.",
                        vec![name(gun.weapon), name(ammo)],
                    ),
                    None => (
                        "%s(을)를 재장전합니다.",
                        "You reload the %s.",
                        vec![name(gun.weapon)],
                    ),
                }
            }
            _ => return None,
        };
        let words = self.language.text(ko, en);
        Some(crate::translate::format_printf(words, &names))
    }

    /// `sounds::process_sound_markers` and the end of `smash` for the last
    /// blow of the survivor. A blow without a sound says nothing.
    pub(super) fn struck(&self, game: &Mission) -> Vec<(Tone, String)> {
        let world = &game.world;
        let Some(blow) = world.struck() else {
            return Vec::new();
        };
        let lang = self.language;
        let mut lines = Vec::new();
        if !blow.sound.trim().is_empty() {
            let mut sound = lang.sound(&blow.sound);
            if !sound.ends_with(['.', '!', '?', '…']) {
                sound.push('.');
            }
            lines.push((
                Tone::Warn,
                match (blow.unseen, lang.korean()) {
                    (None, true) => format!("{sound}(을)를 들었습니다."),
                    (None, false) => format!("You hear {sound}"),
                    (Some(from), true) => {
                        format!("{}에서 {sound} (이)가 들립니다.", lang.compass_name(from))
                    }
                    (Some(from), false) => {
                        let from = lang.compass_name(from).to_lowercase();
                        format!("From the {from} you hear {sound}")
                    }
                },
            ));
        }
        for words in blow.nerves.into_iter().flat_map(|n| n.words()) {
            lines.push((Tone::Warn, lang.text(&words.ko, &words.en).to_owned()));
        }
        let hard = blow.unharmed.as_deref();
        let data = world.map().catalog();
        if let Some(tile) = hard.and_then(|id| data.furniture(id).or_else(|| data.terrain(id))) {
            let name = self.ground_name(tile);
            lines.push((
                Tone::Plain,
                if lang.korean() {
                    format!("{name}(은)는 좀처럼 부서질 것 같지 않습니다.")
                } else {
                    format!("You don't seem to be damaging the {name}.")
                },
            ));
        }
        lines
    }

    /// What BN prints when a resident the survivor sees looks after itself.
    pub(crate) fn resident_deed(&self, game: &Mission, deed: &ResidentDeed) -> Option<String> {
        let korean = self.language.korean();
        let name = |id: u32| {
            let npc = game.world.npc(id)?;
            Some(
                self.language
                    .resident_name(&game.world, &npc.name)
                    .to_owned(),
            )
        };
        let item = |kind| self.item(game, kind).1;
        let who = name(deed.who)?;
        Some(match &deed.act {
            Deed::Treats {
                patient: Some(patient),
                item: used,
            } if *patient == deed.who => {
                let used = item(*used);
                if korean {
                    format!("{who}: {used} 사용")
                } else {
                    format!("{who} applies a {used}.")
                }
            }
            Deed::Treats {
                patient: Some(patient),
                ..
            } => {
                let patient = name(*patient)?;
                if korean {
                    format!("{who}이(가) {patient}을(를) 치료합니다.")
                } else {
                    format!("{who} heals {patient}.")
                }
            }
            Deed::Treats { patient: None, .. } => {
                if korean {
                    format!("{who}이(가) 당신을 치료합니다.")
                } else {
                    format!("{who} heals you.")
                }
            }
            Deed::Coming { patient } => {
                let patient = match patient {
                    Some(patient) => name(*patient)?,
                    None => self.language.text("너", "you").into(),
                };
                if korean {
                    format!("{who}: \"가만히 있어, {patient}. 지금 갈게.\"")
                } else {
                    format!("{who}: \"Hold still {patient}, I'm coming to help you.\"")
                }
            }
            Deed::Eats { item: eaten } => {
                let eaten = item(*eaten);
                if korean {
                    format!("{who}이(가) {eaten}을(를) 먹습니다.")
                } else {
                    format!("{who} eats a {eaten}.")
                }
            }
            Deed::Medicates { item: taken } => {
                let taken = item(*taken);
                if korean {
                    format!("{who}이(가) {taken}을(를) 복용합니다.")
                } else {
                    format!("{who} takes some {taken}.")
                }
            }
            Deed::Wants { item: seen } => {
                let seen = item(*seen);
                if korean {
                    format!("{who}: \"잠깐, 저 {seen} 좀 주울게.\"")
                } else {
                    format!("{who}: \"Hold on, I want to pick up that {seen}.\"")
                }
            }
            Deed::Takes { items } => match items[..] {
                [one] => {
                    let one = item(one);
                    if korean {
                        format!("{who}이(가) {one}을(를) 줍습니다.")
                    } else {
                        format!("{who} picks up a {one}.")
                    }
                }
                [one, other] => {
                    let (one, other) = (item(one), item(other));
                    if korean {
                        format!("{who}이(가) {one}과(와) {other}을(를) 줍습니다.")
                    } else {
                        format!("{who} picks up a {one} and a {other}.")
                    }
                }
                _ => {
                    if korean {
                        format!("{who}이(가) 물품 여러 개를 줍습니다.")
                    } else {
                        format!("{who} picks up several items.")
                    }
                }
            },
        })
    }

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
        if cost < LONG {
            let time = format!("  {} s", seconds(cost));
            if text.ends_with(&time) {
                text.truncate(text.len() - time.len());
            }
        }
        // Blows and bleeding have lines of their own. A short action without
        // new wounds only repeats those that the screen still shows.
        let stale = cost < LONG && (unexplained(game) == 0 || !passed);
        let block = format!("  {} {}", tr("막기", "Block"), game.world.blocked_damage());
        let hit = format!("  {} -{} HP", tr("피격", "You"), game.world.damage_taken());
        if stale || passed && blows(game).next().is_some() {
            text = text.replacen(&block, "", 1);
        }
        if stale || passed && itemized(game) {
            text = text.replacen(&hit, "", 1);
        }
        // The words of the status line end at its first detail.
        let end = text.find("  ").unwrap_or(text.len());
        let words = &text[..end];
        let said = match outcome {
            // The pickup lines name each stack already.
            Outcome::Moved | Outcome::PickedUp(_) => {
                words == self.pickup_words(game)
                    || words == tr("보급품 획득", "Supplies collected.")
            }
            Outcome::Waited => words == tr("잠시 기다렸습니다.", "Waited."),
            // The map shows a door that moved. BN says nothing about it.
            Outcome::Opened | Outcome::Closed => true,
            _ => false,
        };
        if said {
            text.replace_range(..end, "");
            text = text.trim_start().to_owned();
        }
        (!text.is_empty()).then_some(text)
    }

    /// The words of `drop_on_map` for a drop on purpose. Without a note, as
    /// in an older save, the ground has a name only where the item lies
    /// underfoot.
    pub(crate) fn dropped(&self, game: &Mission, item: Item, note: Option<DropNote>) -> String {
        // The status line of a player without language files says what the log
        // keeps.
        if matches!(self.language, Language::Ko) {
            let language = Tongue::message_korean();
            return Self { language, ..*self }.dropped(game, item, note);
        }
        let world = &game.world;
        let here = world.player();
        let name = note.map_or_else(
            || self.language.item_name_of(world, item).to_owned(),
            |note| self.counted_name(world, note.id, item, note.units),
        );
        let at = match note {
            Some(note) => (note.at == here || world.can_see(note.at)).then_some(note.at),
            None => {
                let below = world.items_at(here).iter().any(|&(kind, _)| kind == item);
                below.then_some(here)
            }
        };
        let cell = at.and_then(|at| world.map().at(at));
        let ground = cell.map(|cell| self.ground_name(cell.furniture.unwrap_or(cell.terrain)));
        // What one cannot walk on, such as a locker, holds the item.
        let inside = note.is_some() && cell.is_some_and(|cell| cell.move_cost().is_none());
        let several = note.is_some_and(|note| note.several);
        match (self.language.korean(), ground) {
            (true, Some(ground)) => match (several, inside) {
                (true, true) => format!("{ground}에 몇 가지 물품을 넣었습니다."),
                (true, false) => format!("{ground}에 몇 가지 물품을 버렸습니다."),
                (false, true) => format!("{name}(을)를 {ground}에 두었습니다."),
                (false, false) => format!("{name}(을)를 {ground}에 버렸습니다."),
            },
            (true, None) if several => "몇 가지 물품을 버렸습니다.".to_owned(),
            (true, None) => format!("{name}(을)를 버렸습니다."),
            (false, Some(ground)) => {
                let way = if inside { "in" } else { "on" };
                let verb = if inside { "put" } else { "drop" };
                if several {
                    format!("You {verb} several items {way} the {ground}.")
                } else {
                    format!("You {verb} your {name} {way} the {ground}.")
                }
            }
            (false, None) if several => "You drop several items.".to_owned(),
            (false, None) => format!("You drop your {name}."),
        }
    }

    /// The last special attack of a monster, also one without a blow such as a
    /// howl. An attack that the survivor neither sees, hears nor feels is no
    /// news.
    fn special_attack(&self, game: &Mission) -> Option<String> {
        use SpecialAttack::*;
        let attack = game.world.last_special_attack()?;
        let text = self.language.special(attack);
        // Campaigns with older rules do not keep who it was.
        let who = game.world.last_special_attacker();
        let who = who.map(|id| Combatant::Monster(id.to_owned()));
        // Another of its kind in sight must not name an unseen attacker.
        let unseen =
            blows(game).any(|blow| blow.unseen_attacker && who.as_ref() == Some(&blow.attacker));
        if let Some(who) = who.as_ref().filter(|who| !unseen && in_sight(game, who)) {
            return Some(format!("{text}  {}", self.actor(game, who)));
        }
        let heard = matches!(attack, Shriek | ShriekAlert | ShriekStun | Howl | Rattle);
        let felt = blows(game).any(|blow| who.as_ref().map_or(true, |who| blow.attacker == *who));
        (heard || felt).then(|| text.to_owned())
    }

    /// One blow against the survivor. It names the attacker as the combat
    /// page does.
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
        for id in &attack.effects {
            text.push_str(&format!("  {}", super::effects::name(self.language, id, 1)));
        }
        if let Some(block) = &attack.block {
            text.push_str(&format!("  {} {}", tr("막기", "Block"), block.prevented));
        }
        format!("{text}  {}", self.attacker(game, attack))
    }
}

/// The search finds a kind of message by these words.
fn kind(tone: Tone, language: Language) -> &'static str {
    match tone {
        Tone::Plain => language.text("일반", "neutral"),
        Tone::Good => language.text("긍정적", "good"),
        Tone::Warn => language.text("경고", "warning"),
        Tone::Danger => language.text("부정적", "bad"),
        Tone::Muted | Tone::Info => language.text("정보", "info"),
    }
}

/// The Korean words that the log showed before it took those of BN. The search
/// still finds them, but no row shows them.
fn former_kind(tone: Tone) -> Option<&'static str> {
    match tone {
        Tone::Plain => None,
        Tone::Good => Some("좋음"),
        Tone::Warn => Some("주의"),
        Tone::Danger => Some("위험"),
        Tone::Muted | Tone::Info => Some("안내"),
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
    let exact = game.world.shows_exact_time();
    let then = calendar.at(at);
    let mut text = if exact {
        format!("{:02}:{:02}", then.hour, then.minute)
    } else {
        crt_core::World::approx_time_label(then, language.korean()).to_owned()
    };
    if then.days != now.days {
        text = format!("{}{} {text}", then.day, language.text("일", "d"));
    }
    let view = View {
        language,
        color: false,
    };
    let date = view.clock_title(then, exact, false, "", WIDE);
    [text, date.trim().to_owned()]
}

/// Past messages with the newest on top.
pub(crate) fn list(session: &Session, _: &PanelMenu, language: Language) -> ListPanel {
    let tr = |ko, en| language.text(ko, en);
    let game = &session.mission;
    let mut list = ListPanel::new("messages", tr("메시지 기록", "Message log"));
    list.rows = session
        .visible_messages()
        .map(|(id, entry)| {
            let [time, date] = time(game, entry.at, language);
            let text = entry.message.display(&game.world, language);
            let count = if entry.count > 1 {
                format!("×{}", entry.count)
            } else {
                String::new()
            };
            let kind = kind(entry.message.tone(), language);
            let mut row = PanelRow::new(id, [time, text.clone(), count]);
            row.detail = format!("{date}  {kind}  {text}");
            row.terms
                .extend(former_kind(entry.message.tone()).map(String::from));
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
