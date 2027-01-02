//! Longer waits use the normal simulation clock. Stop at the first
//! attack, detonation, injury or death instead of skipping over it. From
//! wave 2 they also stop when a body rises in sight, when something
//! collapses and when an eyebot comes down in view.
//!
//! From wave 1 a survivor can also wait for something other than a time:
//! until the stamina is full or until the weather changes. As in BN, a new
//! enemy in sight ends these two waits, and so does one that comes close.

mod wait;
pub(crate) use wait::WAIT;

use std::collections::{BTreeMap, BTreeSet};

use anyhow::{ensure, Context, Result};
use crt_core::{
    BodyPart, EdgeSubject, EnvironmentalHarm, MonsterAttitude, Outcome, PartHealth, Point, Rising,
    World, MOVES_PER_TURN,
};

use super::{
    interrupt::{Distraction, Interruption, Task},
    Mode, Session,
};
use crate::{
    messages::Message,
    mission::Phase,
    safe_mode::Threat,
    view::{marks::Tone, names::said_languages, seconds, Language},
};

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

/// Why a wait ended early. The screen shows it, because a player who sees
/// only the time cannot know that the next wait would stop as well.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Halt {
    Blast,
    Fight,
    /// Names what took the health when no wound or enemy on the screen does.
    Hurt(Option<EnvironmentalHarm>),
    Wound,
    Rising(Rising),
    /// Something came down, whether or not it hurt.
    Collapse,
    /// An eyebot came down in view.
    Eyebot,
    /// An enemy stands within [`CLOSE`] squares.
    Close {
        survivor: bool,
    },
    /// There are more enemies in sight than a second ago.
    Seen {
        survivor: bool,
    },
}

impl Halt {
    fn kind(self) -> Distraction {
        match self {
            Self::Blast | Self::Collapse => Distraction::Noise,
            Self::Fight | Self::Hurt(_) => Distraction::Attacked,
            Self::Wound => Distraction::Pain,
            Self::Rising(_) | Self::Eyebot | Self::Seen { .. } => Distraction::HostileFar,
            Self::Close { .. } => Distraction::HostileNear,
        }
    }

    /// The first half of BN's question, which names the enemy if it can.
    fn reason(self, world: &World) -> Message {
        let enemies = Enemies::new(world);
        let name = |language: Language| {
            let here = world.player();
            let far = |at: Point| at.x.abs_diff(here.x).max(at.y.abs_diff(here.y));
            let monsters = world.monsters().iter().filter(|m| {
                let mood = world.monster_attitude(m);
                world.can_see_monster(m)
                    && matches!(mood, MonsterAttitude::Attack | MonsterAttitude::Follow)
            });
            let monsters =
                monsters.map(|m| (far(m.position), language.creature_name(world, m).to_owned()));
            let residents = world.npcs().filter(|n| {
                n.alive() && n.hostile && n.zone == world.active_zone() && world.can_see(n.position)
            });
            let residents = residents.map(|n| {
                let name = language.resident_name(world, &n.name);
                (far(n.position), name.to_owned())
            });
            let nearest = monsters.chain(residents).min_by_key(|(far, _)| *far);
            nearest.map(|(_, name)| name)
        };
        let [ko, en] = said_languages().map(name);
        let names = ko.zip(en);
        let (ko, en) = match (self, names) {
            (Self::Close { .. }, Some((ko, en))) => return too_close(&ko, &en),
            (Self::Fight, Some((ko, en))) => (
                format!("{ko}에게 공격받았다!"),
                format!("You were attacked by {en}!"),
            ),
            (Self::Seen { survivor: true }, _) => (
                "적대적인 생존자 발견!".into(),
                "Hostile survivor spotted!".into(),
            ),
            (_, Some((ko, en))) if self.kind() == Distraction::HostileFar && enemies.count == 1 => {
                (format!("{ko} 발견!"), format!("{en} spotted!"))
            }
            _ => match self.kind() {
                Distraction::HostileFar | Distraction::HostileNear => {
                    ("괴물 발견!".into(), "Monsters spotted!".into())
                }
                Distraction::Attacked => ("다쳤다!".into(), "You were hurt!".into()),
                Distraction::Pain => (
                    "악! 갑자기 아픕니다!".into(),
                    "Ouch, something hurts!".into(),
                ),
                Distraction::Noise => ("소음(을)를 들었습니다.".into(), "Heard a noise!".into()),
                Distraction::Alert => unreachable!("only an alarm is an alert"),
                Distraction::TalkedTo | Distraction::Asthma | Distraction::WeatherChange => {
                    unreachable!("not emitted by Look")
                }
            },
        };
        Message::new(Tone::Danger, &ko, &en)
    }

    fn message(self, waited: u64) -> Message {
        // The list of monsters does not name a hostile survivor.
        let (ko, en) = match self {
            Self::Blast => ("폭발이 일어났습니다.", "there was a blast."),
            Self::Fight => ("전투가 벌어졌습니다.", "a fight broke out."),
            Self::Hurt(None) => ("다쳤습니다.", "you were hurt."),
            Self::Hurt(Some(harm)) => match harm {
                EnvironmentalHarm::Cold => ("추위로 다쳤습니다.", "the cold hurt you."),
                EnvironmentalHarm::Heat => ("열기로 다쳤습니다.", "the heat hurt you."),
                EnvironmentalHarm::Acid => ("산에 다쳤습니다.", "acid hurt you."),
                EnvironmentalHarm::Electricity => ("전기에 다쳤습니다.", "electricity hurt you."),
                EnvironmentalHarm::Smoke => ("연기로 다쳤습니다.", "smoke hurt you."),
                EnvironmentalHarm::Poison => ("중독으로 다쳤습니다.", "poison hurt you."),
                EnvironmentalHarm::Radiation => ("방사선으로 다쳤습니다.", "radiation hurt you."),
                EnvironmentalHarm::Drowning => ("물에 빠져 숨이 막힙니다.", "you are drowning."),
            },
            Self::Wound => ("상처가 나빠졌습니다.", "a wound got worse."),
            Self::Rising(Rising::Corpse) => ("시체가 일어났습니다.", "a corpse rose."),
            Self::Rising(Rising::Robot) => ("로봇이 일어섰습니다.", "a robot stood up."),
            Self::Collapse => ("건물이 무너졌습니다.", "something collapsed."),
            Self::Eyebot => ("아이봇이 나타났습니다.", "an eyebot arrived."),
            Self::Close { survivor: false } => ("적이 가까이 있습니다.", "an enemy is close."),
            Self::Close { survivor: true } => (
                "적대 생존자가 가까이 있습니다.",
                "a hostile survivor is close.",
            ),
            Self::Seen { survivor: false } => ("새로운 적이 보입니다.", "a new enemy is in sight."),
            Self::Seen { survivor: true } => {
                ("적대 생존자가 보입니다.", "hostile survivor in sight.")
            }
        };
        let time = seconds(waited);
        Message::new(
            Tone::Warn,
            &format!("대기 중단: {ko}  {time} s"),
            &format!("Wait stopped: {en}  {time} s"),
        )
    }
}

/// BN `wait_finish` and `wait_stamina_finish`. The clock shows how long it was.
fn finished(breath: bool, arrived: bool) -> Message {
    let (ko, en) = match (breath, arrived) {
        (false, _) => ("대기하는 것을 멈춥니다.", "You finish waiting."),
        (true, true) => (
            "긴 기다림 끝에 몸에 활기가 돌아옵니다.",
            "You finish waiting and feel refreshed.",
        ),
        (true, false) => (
            "너무 지루해져서 대기하는 것을 멈춥니다.",
            "You are bored of waiting, so you stop.",
        ),
    };
    Message::new(Tone::Plain, ko, en)
}

/// `game::is_hostile_very_close` for a survivor who travels, with BN's
/// warning. A trip crosses areas, so an enemy behind the border counts too.
/// None if the distractions manager ignores such enemies.
pub(crate) fn close_threat(game: &Session) -> Option<Message> {
    let off = &game.scenario_controls.ignored_distractions;
    if off.contains(&Distraction::HostileNear) {
        return None;
    }
    let world = &game.mission.world;
    if Enemies::new(world).close.is_some() {
        return Some(close_enemy(world));
    }
    let edges = world.visible_edge_creatures(game.mission.scenario_maps()?);
    let near = edges.iter().filter(|enemy| enemy.distance <= CLOSE);
    let [ko, en] = near
        .filter_map(|enemy| {
            let name = |language: Language| match enemy.subject {
                EdgeSubject::Monster { monster, .. } => language.creature_name(world, monster),
                EdgeSubject::Resident(npc) => language.resident_name(world, &npc.name),
            };
            let hostile = match enemy.subject {
                EdgeSubject::Monster { attitude, .. } => attitude == MonsterAttitude::Attack,
                EdgeSubject::Resident(npc) => npc.hostile,
            };
            hostile.then(|| {
                let names = said_languages().map(|tongue| name(tongue).to_owned());
                (enemy.distance, names)
            })
        })
        .min_by_key(|(distance, _)| *distance)?
        .1;
    Some(too_close(&ko, &en))
}

/// What a survivor who travels knew before a step.
pub(crate) struct Vigil {
    at: u64,
    hp: u16,
    pain: u16,
    wounds: usize,
    threats: Vec<Threat>,
}

impl Vigil {
    pub(crate) fn new(game: &Session) -> Self {
        let world = &game.mission.world;
        Self {
            at: world.elapsed_moves(),
            hp: world.hp(),
            pain: world.perceived_pain(),
            wounds: wounds(world),
            threats: game.safe_mode.visible_threats(&game.mission).collect(),
        }
    }

    /// What BN asks about since then: `Character::on_hurt`,
    /// `react_to_felt_pain` and `game::mon_info_update`, in this order. None if
    /// there is no news or the distractions manager ignores all of it.
    pub(crate) fn news(&self, now: &Self, game: &Session) -> Option<Message> {
        let world = &game.mission.world;
        let hurt = now.hp < self.hp || now.at != self.at && world.damage_taken() > 0;
        let blow = if world.survivor_fought() {
            Halt::Fight
        } else {
            Halt::Hurt(None)
        };
        let pain = now.wounds > self.wounds || now.pain >= self.pain + 2;
        let felt = [hurt.then_some(blow), pain.then_some(Halt::Wound)];
        let off = &game.scenario_controls.ignored_distractions;
        let seen = || {
            let ignored = off.contains(&Distraction::HostileFar);
            (!ignored).then(|| self.spotted(now, world)).flatten()
        };
        let mut felt = felt.into_iter().flatten();
        felt.find(|halt| !off.contains(&halt.kind()))
            .map(|halt| halt.reason(world))
            .or_else(seen)
    }

    /// BN compares only how many there are and names a single newcomer.
    fn spotted(&self, now: &Self, world: &World) -> Option<Message> {
        let more = now.threats.len().checked_sub(self.threats.len())?;
        let known = |t: &Threat| self.threats.iter().any(|old| old.key == t.key);
        let mut new = now.threats.iter().filter(|t| !t.resident && !known(t));
        let (ko, en) = match (more, new.next()) {
            (0, _) => return None,
            (1, Some(Threat { name: [ko, en], .. })) => {
                (format!("{ko} 발견!"), format!("{en} spotted!"))
            }
            (1, None) => return Some(Halt::Seen { survivor: true }.reason(world)),
            _ => ("괴물 발견!".into(), "Monsters spotted!".into()),
        };
        Some(Message::new(Tone::Danger, &ko, &en))
    }
}

/// "The %s is dangerously close!"
fn too_close(ko: &str, en: &str) -> Message {
    let ko = format!("{ko}(이)가 위험할 정도로 가깝습니다!");
    let en = format!("The {en} is dangerously close!");
    Message::new(Tone::Danger, &ko, &en)
}

/// Use the same name and warning when danger interrupts a sleep attempt.
pub(super) fn close_enemy(world: &World) -> Message {
    Halt::Close { survivor: false }.reason(world)
}

/// What the survivor knew before a stretch of work that is not a wait.
pub(crate) struct Look {
    enemies: Enemies,
    wounds: usize,
    explosives: usize,
    hp: u16,
    pain: u16,
}

impl Look {
    pub(crate) fn new(world: &World) -> Self {
        Self {
            enemies: Enemies::new(world),
            wounds: wounds(world),
            explosives: world.active_explosives().len(),
            hp: world.hp(),
            pain: world.perceived_pain(),
        }
    }

    /// Why the work stopped since then: the kind and BN's words for it. None
    /// for a reason that BN does not ask about, such as a survivor who faints.
    pub(super) fn news(&self, world: &World) -> Option<(Distraction, Message)> {
        if world.hp() == 0 || world.passed_out() {
            return None;
        }
        let seen = Enemies::new(world);
        let halt = if world.survivor_fought() {
            Halt::Fight
        } else if world.hp() < self.hp || world.damage_taken() > 0 {
            Halt::Hurt(world.environmental_harm())
        } else if let Some(body) = world.rising() {
            Halt::Rising(body)
        } else if let Some(survivor) = seen.close {
            Halt::Close { survivor }
        } else if seen.count > self.enemies.count {
            Halt::Seen {
                survivor: seen.survivors > self.enemies.survivors,
            }
        } else if wounds(world) > self.wounds || world.perceived_pain() >= self.pain + 2 {
            Halt::Wound
        } else if world.active_explosives().len() != self.explosives {
            Halt::Blast
        } else if world.last_collapse().is_some() {
            Halt::Collapse
        } else {
            return None;
        };
        Some((halt.kind(), halt.reason(world)))
    }

    /// The reason of disturbed work that has no news: an enemy was out of
    /// sight for a moment, so the count at the end is that of the start.
    pub(super) fn seen_again(world: &World) -> Option<(Distraction, Message)> {
        let seen = Enemies::new(world);
        let halt = Halt::Seen {
            survivor: seen.survivors > 0,
        };
        (seen.count > 0 && world.hp() > 0 && !world.passed_out())
            .then(|| (halt.kind(), halt.reason(world)))
    }
}

/// What a wait without a fixed time compares after each second.
struct Watch {
    /// The weather at the start, or none while catching breath.
    sky: Option<String>,
    enemies: Enemies,
    wounds: usize,
}

impl Watch {
    fn new(world: &World, key: char) -> Option<Self> {
        matches!(key, BREATH | WEATHER).then(|| Self {
            sky: world
                .weather()
                .filter(|_| key == WEATHER)
                .map(|w| w.id.clone()),
            enemies: Enemies::new(world),
            wounds: wounds(world),
        })
    }

    /// Whether the awaited moment has come.
    fn arrived(&self, world: &World) -> bool {
        match &self.sky {
            Some(sky) => world.weather().is_some_and(|w| w.id != *sky),
            None => !winded(world),
        }
    }

    /// The danger that ends the wait early. It also takes note of what is in
    /// sight now, so ask once after each second.
    fn danger(&mut self, world: &World, heeds: impl Fn(Distraction) -> bool) -> Option<Halt> {
        let mut seen = Enemies::new(world);
        let wounds = wounds(world);
        seen.close = seen.close.filter(|_| heeds(Distraction::HostileNear));
        let danger = if wounds > self.wounds && heeds(Distraction::Pain) {
            Some(Halt::Wound)
        } else if let Some(survivor) = seen.close {
            Some(Halt::Close { survivor })
        } else if seen.count > self.enemies.count && heeds(Distraction::HostileFar) {
            let survivor = seen.survivors > self.enemies.survivors;
            Some(Halt::Seen { survivor })
        } else {
            None
        };
        (self.enemies, self.wounds) = (seen, wounds);
        danger
    }
}

/// Danger tracking during timed waits: interrupts when a visible non-hostile
/// NPC is hurt/killed or a hostile comes within [`CLOSE`] squares.
struct TimedWatch {
    allies: BTreeMap<u32, u16>,
    /// A wait that asks also stops at a new enemy in sight, as in BN.
    enemies: Option<Enemies>,
}

impl TimedWatch {
    fn new(world: &World, key: char, asks: bool) -> Option<Self> {
        (!matches!(key, BREATH | WEATHER) && world.in_wave(crt_core::gates::WAIT_DANGER_INTERRUPT))
            .then(|| Self {
                allies: visible_allies(world),
                enemies: asks.then(|| Enemies::new(world)),
            })
    }

    fn danger(&mut self, world: &World, heeds: impl Fn(Distraction) -> bool) -> Option<Halt> {
        let mut seen = Enemies::new(world);
        seen.close = seen.close.filter(|_| heeds(Distraction::HostileNear));
        let allies = visible_allies(world);
        let ally_hurt = self.allies.iter().any(|(id, &hp)| match allies.get(id) {
            Some(&now_hp) => now_hp < hp,
            None => world.npc(*id).is_some_and(|n| {
                n.zone == world.active_zone()
                    && world.can_see(n.position)
                    && (!n.alive() || n.hp < hp)
            }),
        });
        let more = self
            .enemies
            .as_ref()
            .is_some_and(|old| seen.count > old.count && heeds(Distraction::HostileFar));
        let survivors = self.enemies.as_ref().map_or(0, |old| old.survivors);
        let danger = if ally_hurt && heeds(Distraction::Attacked) {
            Some(Halt::Fight)
        } else if let Some(survivor) = seen.close {
            Some(Halt::Close { survivor })
        } else {
            let survivor = seen.survivors > survivors;
            more.then_some(Halt::Seen { survivor })
        };
        self.allies = allies;
        if let Some(old) = &mut self.enemies {
            *old = seen;
        }
        danger
    }
}

fn visible_allies(world: &World) -> BTreeMap<u32, u16> {
    world
        .npcs()
        .filter(|n| {
            n.alive() && !n.hostile && n.zone == world.active_zone() && world.can_see(n.position)
        })
        .map(|n| (n.id, n.hp))
        .collect()
}

/// The enemies in sight.
#[derive(Default)]
struct Enemies {
    count: usize,
    /// How many of them are residents and not monsters.
    survivors: usize,
    /// Set when one that attacks and does not only follow is near, and true
    /// when it is a resident.
    close: Option<bool>,
}

impl Enemies {
    fn new(world: &World) -> Self {
        let monsters = world.monsters().iter().filter_map(|m| {
            if !world.can_see_monster(m) {
                return None;
            }
            let mood = world.monster_attitude(m);
            matches!(mood, MonsterAttitude::Attack | MonsterAttitude::Follow).then_some((
                m.position,
                mood == MonsterAttitude::Attack,
                false,
            ))
        });
        let residents = world
            .npcs()
            .filter(|n| {
                n.alive() && n.hostile && n.zone == world.active_zone() && world.can_see(n.position)
            })
            .map(|n| (n.position, true, true));
        let mut enemies = Self::default();
        for (at, attacks, survivor) in monsters.chain(residents) {
            enemies.count += 1;
            enemies.survivors += usize::from(survivor);
            if attacks && near(world.player(), at) {
                enemies.close.get_or_insert(survivor);
            }
        }
        enemies
    }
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

    pub(super) fn rest_key(&mut self, key: char, origin: super::KeyOrigin) -> Result<()> {
        if key == '~' {
            self.cancel();
            return Ok(());
        }
        if key == 'z' && self.mission.world.needs().is_some() {
            self.sleeping = !self.sleeping;
            return Ok(());
        }
        if key == super::alarm::KEY && super::alarm::offered(&self.mission.world) {
            self.alarm_menu = !self.alarm_menu;
            return Ok(());
        }
        if self.alarm_menu {
            return self.alarm_key(key, origin);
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
        let report = self.advance_rest(key, moves)?;
        self.legacy_pickup = None;
        self.commands.truncate(self.committed);
        self.commands.extend(['~', key]);
        self.commit_commands();
        if let Some(message) = report {
            self.tell(message);
        }
        if matches!(origin, super::KeyOrigin::Player) {
            self.ask_interrupted();
        }
        Ok(())
    }

    /// The web list records its own choice. Both histories run the same
    /// simulation and stop at the same injury, threat, weather change or alarm.
    pub(super) fn advance_rest(&mut self, key: char, moves: u32) -> Result<Option<Message>> {
        self.rest_until(key, moves, None)
    }

    /// Wait and leave a question behind if something disturbs it. `ignored`
    /// adds to what the manager has turned off, for this wait alone.
    pub(super) fn wait_asking(
        &mut self,
        key: char,
        moves: u32,
        ignored: BTreeSet<Distraction>,
    ) -> Result<()> {
        if let Some(report) = self.rest_until(key, moves, Some(ignored))? {
            self.tell(report);
        }
        Ok(())
    }

    fn rest_until(
        &mut self,
        key: char,
        moves: u32,
        ignored: Option<BTreeSet<Distraction>>,
    ) -> Result<Option<Message>> {
        let imported = super::interrupt::imported_waits(&self.mission);
        // An imported wait keeps its numbered menu's stop rules on resume.
        let asks_all = ignored.is_some() && !imported;
        let ignored = ignored.unwrap_or_default();
        // A scenario's original numbered waits predate the manager.
        let off = &self.scenario_controls.ignored_distractions;
        let heeds =
            |kind| !ignored.contains(&kind) && (!(asks_all || imported) || !off.contains(&kind));
        let asks_alarm = imported
            || self.mission.scenario_world()
                && self.mission.world.in_wave(crt_core::gates::WAIT_ASKS);
        // An older campaign has the time in its status line and no such report.
        let says_end = self.mission.asks_at_pickup();
        let game = &mut self.mission;
        game.clear_work_reports();
        let world = &mut game.world;
        let then = world.elapsed_moves();
        let end = then
            .checked_add(u64::from(moves))
            .context("world clock overflow")?;
        let mut watch = Watch::new(world, key);
        let mut timed_watch = TimedWatch::new(world, key, asks_all);
        let mut halt = None;
        let mut timed_halt = false;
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
                || (timed_watch.is_some() && world.npcs().any(|n| n.alive() && n.hostile))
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
            if let Some(left) = world.until_alarm() {
                step = u64::from(step).min(left) as u32;
            }
            let noticed = world.timed_event_report();
            world.advance_wait(step)?;
            // A nap ends the wait, and `settle` plays it.
            // A ringing alarm may leave part of this wait for the player to finish.
            if world.alarm_rang() || world.sleep_rules() && world.passed_out() {
                break;
            }
            use Distraction::{Attacked, HostileFar, Noise};
            halt = if world.active_explosives().len() != explosives && heeds(Noise) {
                Some(Halt::Blast)
            } else if world.survivor_fought() && heeds(Attacked) {
                Some(Halt::Fight)
            } else if world.damage_taken() > 0 && heeds(Attacked) {
                Some(Halt::Hurt(world.environmental_harm()))
            } else if let Some(body) = world.rising().filter(|_| heeds(HostileFar)) {
                Some(Halt::Rising(body))
            } else if world.in_wave(2) && world.last_collapse().is_some() && heeds(Noise) {
                Some(Halt::Collapse)
            } else if world.timed_event_report() != noticed && heeds(HostileFar) {
                // Only rules that have waiting events can report one.
                Some(Halt::Eyebot)
            } else if let Some(h) = watch.as_mut().and_then(|w| w.danger(world, heeds)) {
                Some(h)
            } else {
                let h = timed_watch.as_mut().and_then(|w| w.danger(world, heeds));
                timed_halt = h.is_some();
                h
            };
            if halt.is_some() || watch.as_ref().is_some_and(|w| w.arrived(world)) {
                break;
            }
        }
        if world.hp() == 0 {
            game.phase = Phase::Dead;
        }
        let waited = world.elapsed_moves() - then;
        game.last = Some((Outcome::Waited, waited));
        if game.phase.finished() {
            self.scenario_controls.interrupted = None;
            return Ok(None);
        }
        // BN asks about an audible alarm only while there is still an
        // activity to finish. The clock and the log consume the ring once.
        let left = end.saturating_sub(world.elapsed_moves());
        let question = if asks_alarm
            && world.alarm_rang()
            && !world.passed_out()
            && !watch.as_ref().is_some_and(|w| w.arrived(world))
        {
            Some((Distraction::Alert, super::sleep::alarm_rang()))
        } else {
            halt.filter(|h| {
                asks_all
                    || imported
                        && !self.replay_stops_wait
                        && timed_halt
                        && matches!(h, Halt::Close { .. })
            })
            .map(|h| (h.kind(), h.reason(world)))
        };
        self.scenario_controls.interrupted = question.and_then(|(kind, reason)| {
            Some(Interruption {
                rest: None,
                at: world.elapsed_moves(),
                task: Task::Wait {
                    key,
                    left: u32::try_from(left).ok().filter(|&left| left > 0)?,
                },
                kind,
                ignored,
                reason,
            })
        });
        let arrived = watch.as_ref().is_some_and(|watch| watch.arrived(world));
        let whole = says_end && halt.is_none() && self.scenario_controls.interrupted.is_none();
        if whole && (left == 0 || arrived) {
            return Ok(Some(finished(key == BREATH, arrived)));
        }
        // Earlier waits report a blast, a fight and an open wound anyway,
        // but not that cold or an illness ended the wait.
        Ok(halt
            .filter(|h| {
                !asks_all
                    && self.scenario_controls.interrupted.is_none()
                    && (watch.is_some()
                        || timed_halt
                        || matches!(h, Halt::Hurt(Some(_))) && world.in_wave(1))
            })
            .map(|h| h.message(waited)))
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
            status::Status,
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
            let mut game = campaign(CampaignRules::pinned(), None);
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

    /// A wasp hates the bee beside it and neither cares about the survivor.
    /// Their fight is in sight, and the minute of waiting passes in full.
    #[test]
    fn a_fight_between_monsters_ends_no_wait() {
        let mut game = open(start(10_000));
        game.key('a').unwrap();
        let w = &mut game.mission.world;
        let me = w.player();
        let west = |squares| Point {
            x: me.x - squares,
            ..me
        };
        w.spawn_monster(west(4), "mon_wasp").unwrap();
        w.spawn_monster(west(5), "mon_bee").unwrap();
        let (then, hp) = (w.elapsed_moves(), w.monsters().last().unwrap().hp);
        game.replay("~1").unwrap();
        let w = &game.mission.world;
        assert_eq!(w.elapsed_moves() - then, u64::from(60 * MOVES_PER_TURN));
        // The wasp can also fly past the bicycle to fight the nearby zombie;
        // either monster-vs-monster fight must leave the full wait uninterrupted.
        let bee_hurt = w
            .monsters()
            .iter()
            .find(|m| m.kind.id() == "mon_bee")
            .map_or(true, |m| m.hp < hp);
        let zombie_hurt = w
            .monsters()
            .iter()
            .any(|m| m.kind.id() == "mon_zombie" && m.hp < 80);
        let wasp_hurt = w
            .monsters()
            .iter()
            .find(|m| m.kind.id() == "mon_wasp")
            .is_some_and(|m| m.hp < 100);
        assert!(bee_hurt || (zombie_hurt && wasp_hurt));
    }

    /// A wait of 60 s ignores a pet attacked out of sight, while an attack on
    /// a follower in sight stops it with `Halt::Fight`.
    #[test]
    fn follower_attacked_stops_wait_but_unseen_pet_does_not() {
        let rows = serde_json::json!([
            {"type":"terrain","id":"t_floor","name":"floor","symbol":".","move_cost":2,"flags":["TRANSPARENT"]},
            {"type":"terrain","id":"t_wall","name":"wall","symbol":"#","move_cost":0},
            {"type":"MONSTER_FACTION","name":"","by_mood":""},
            {"type":"MONSTER_FACTION","name":"hunters","by_mood":["human","player","herbivore"]},
            {"type":"MONSTER","id":"hunter","name":"hunter","default_faction":"hunters","hp":200,
                "speed":100,"attack_cost":100,"aggression":100,"morale":100,"vision_day":40,
                "vision_night":40,"melee_skill":50,"melee_dice":5,"melee_dice_sides":1,
                "flags":["SEES"]},
            {"type":"MONSTER","id":"cow","name":"cow","default_faction":"herbivore","hp":20,
                "speed":100,"melee_dice":0,"aggression":-5,"flags":["SEES","PET_WONT_FOLLOW"]},
        ]);
        let data = Box::leak(Box::new(
            crt_core::Catalog::from_json(&rows.to_string()).unwrap(),
        ));
        let comm = crt_core::community::CommunityCatalog::from_json(
            &serde_json::json!([
                {"type": "faction", "id": "your_followers", "name": "Followers",
                    "likes_u": 100, "respects_u": 100, "mon_faction": "player"},
                {"type": "npc_class", "id": "cook_class", "name": "Cook",
                    "job_description": "cook", "bonus_dex": -8},
                {"type": "npc", "id": "ally", "name_unique": "Ally", "class": "cook_class",
                    "faction": "your_followers"},
            ])
            .to_string(),
        )
        .unwrap();
        let make = |map_rows: &[&str]| {
            let spec: crt_core::MapSpec = serde_json::from_value(serde_json::json!({
                "rows": map_rows, "fill_ter": "t_floor", "terrain": {"#": "t_wall"}
            }))
            .unwrap();
            let mut mission = open(start(10_000)).mission;
            let mut w =
                crt_core::World::new(spec.build(data).unwrap(), Point { x: 0, y: 0 }).unwrap();
            w.enable_wave(Wave::CURRENT).unwrap();
            w.set_survivor(Survivor::new(data)).unwrap();
            w.seed_combat(42);
            w.enable_injuries().unwrap();
            w.enable_combat().unwrap();
            w.enable_lifecycle(42).unwrap();
            w.enable_community(&comm).unwrap();
            mission.world = w;
            Session::new(mission)
        };

        // Follower in sight: attacked on second 1, wait halts immediately.
        let mut game = make(&["...................."]);
        let w = &mut game.mission.world;
        let id = w.spawn_npc("ally", Point { x: 1, y: 0 }).unwrap();
        w.interact_npc(id, crt_core::community::NpcAction::Follow)
            .unwrap();
        w.spawn_monster(Point { x: 2, y: 0 }, "hunter").unwrap();
        let then = w.elapsed_moves();
        game.replay("~1").unwrap();
        assert!(game.mission.world.elapsed_moves() - then < u64::from(60 * MOVES_PER_TURN));
        assert!(game.mission.world.survivor_fought());

        // Pet attacked behind a wall: full 60 s wait completes.
        let mut unseen = make(&["..#.................", "..#................."]);
        let w = &mut unseen.mission.world;
        w.spawn_monster(Point { x: 5, y: 0 }, "hunter").unwrap();
        w.spawn_monster(Point { x: 6, y: 0 }, "cow").unwrap();
        let then = w.elapsed_moves();
        unseen.replay("~1").unwrap();
        assert_eq!(
            unseen.mission.world.elapsed_moves() - then,
            u64::from(60 * MOVES_PER_TURN)
        );
    }

    /// Stand in the west doorway of the shelter. A zombie six squares away
    /// that was there before is no news, so the wait goes on until it comes
    /// close, and ends before the first blow. A new zombie is news at once,
    /// and one within five squares ends every wait.
    #[test]
    fn an_enemy_ends_both_waits_before_it_strikes() {
        for key in [BREATH, WEATHER] {
            let mut game = open(start(0));
            // One zombie outside would walk into the view through a window.
            let world = &mut game.mission.world;
            let strays: Vec<_> = world.monsters().iter().map(|m| m.position).collect();
            assert!(strays.into_iter().all(|at| world.kill_test_monster(at)));
            // Walk next to the closed west curtain (97,77) and open it so the west lawn is in sight.
            game.key('a').unwrap();
            game.key('a').unwrap();
            game.key('a').unwrap();
            game.key('O').unwrap();
            game.key('a').unwrap();
            let me = game.mission.world.player();
            let west = |squares| Point {
                x: me.x - squares,
                ..me
            };
            let mut fresh = game.mission.world.clone();
            let mut watch = Watch::new(&fresh, key).unwrap();
            assert_eq!(watch.danger(&fresh, |_| true), None);
            fresh.spawn_monster(west(6), "mon_zombie").unwrap();
            let seen = Some(Halt::Seen { survivor: false });
            assert_eq!(watch.danger(&fresh, |_| true), seen);
            assert_eq!(watch.danger(&fresh, |_| true), None);
            fresh.spawn_monster(west(5), "mon_zombie").unwrap();
            for _ in 0..2 {
                let close = Some(Halt::Close { survivor: false });
                assert_eq!(watch.danger(&fresh, |_| true), close);
                assert!(!watch.arrived(&fresh));
            }

            let w = &mut game.mission.world;
            w.spawn_monster(west(6), "mon_zombie").unwrap();
            let sky = w.weather().unwrap().id.clone();
            let then = w.elapsed_moves();
            game.replay(&format!("~{key}")).unwrap();
            let w = &game.mission.world;
            let waited = w.elapsed_moves() - then;
            assert!(waited > 0 && waited < u64::from(BREATH_LIMIT));
            let close = Halt::Close { survivor: false };
            assert_eq!(game.report, Some(close.message(waited)));
            assert!(winded(w) && w.weather().unwrap().id == sky);
            assert_eq!(Enemies::new(w).close, Some(false));
            assert_eq!(w.damage_taken(), 0);
            assert!(w.combat_report().is_none());
        }
    }

    /// A wait that ends early names the danger next to the time, in both
    /// languages and sizes and also after a save. Only the next action takes
    /// the reason away. A wait that reaches its goal has nothing to explain.
    #[test]
    fn an_early_end_names_its_reason() {
        let start = |stamina| Start {
            campaign_rules: crate::mission::CampaignRules::pinned(),
            ..start(stamina)
        };
        let told = |game: &Session, reason: Option<(&str, &str, u64)>| {
            each_screen(game, |language, frame| {
                let head = language.text("대기 중단: ", "Wait stopped: ");
                assert_eq!(frame.contains(head), reason.is_some(), "{frame}");
                if let Some((ko, en, waited)) = reason {
                    let line = format!("{head}{}  {} s", language.text(ko, en), seconds(waited));
                    assert!(frame.contains(&line), "{line}: {frame}");
                }
            });
        };
        let wait = |game: &mut Session, key| {
            let then = game.mission.world.elapsed_moves();
            game.replay(&format!("~{key}")).unwrap();
            game.mission.world.elapsed_moves() - then
        };
        let hurt = ("연기로 다쳤습니다.", "smoke hurt you.");
        let close = ("적이 가까이 있습니다.", "an enemy is close.");
        let hostile = (
            "적대 생존자가 가까이 있습니다.",
            "a hostile survivor is close.",
        );
        for key in [BREATH, WEATHER] {
            let mut game = open(Start {
                hazard: Some((FieldKind::Smoke, 2)),
                ..start(0)
            });
            let waited = wait(&mut game, key);
            told(&game, Some((hurt.0, hurt.1, waited)));
            told(&reload(&game), Some((hurt.0, hurt.1, waited)));

            let mut game = open(start(0));
            game.key('a').unwrap();
            let me = game.mission.world.player();
            let west = Point { x: me.x - 5, ..me };
            let w = &mut game.mission.world;
            w.spawn_monster(west, "mon_zombie").unwrap();
            // Each further wait stops after a second and has to say it again.
            for _ in 0..2 {
                let waited = wait(&mut game, key);
                assert!(waited <= u64::from(MOVES_PER_TURN));
                told(&game, Some((close.0, close.1, waited)));
                game.key('~').unwrap();
                game.cancel();
                told(&game, Some((close.0, close.1, waited)));
            }
            game.key('.').unwrap();
            told(&game, None);
        }
        // Walk up to the camp of the bandits. Its hostile residents are not
        // on the list of monsters.
        let quest = Some("MISSION_FREE_MERCHANTS_EVAC_2");
        let mut game = campaign(CampaignRules::pinned(), quest);
        game.replay("\"a.aeddvag>>>>>>>>d").unwrap();
        let waited = wait(&mut game, WEATHER);
        told(&game, Some((hostile.0, hostile.1, waited)));
        told(&reload(&game), Some((hostile.0, hostile.1, waited)));

        let mut game = open(start(checkout().0.stamina_rules().maximum - 5_000));
        game.replay("~9").unwrap();
        told(&game, None);
        game.replay("~#").unwrap();
        told(&game, None);
    }

    /// Freeze the survivor in icy air, then add bile to the square. The status
    /// row shows a field and not the weather, so the message has to say that it
    /// was the cold that ended the wait. An hour, which has no other reason to
    /// stop early, must say so too. Earlier campaigns keep the plain report of
    /// an hour, here in smoke.
    #[test]
    fn a_wait_names_the_cold_and_not_the_bile() {
        for key in [WEATHER, '3'] {
            let mut game = open(start(0));
            let w = &mut game.mission.world;
            let here = w.player();
            while w.exposure().unwrap().parts.unwrap()[0].cold() < 2 {
                w.add_field(here, FieldKind::ColdAir4, 3).unwrap();
                w.advance_time(60 * MOVES_PER_TURN).unwrap();
                assert!(w.elapsed_moves() < u64::from(1800 * MOVES_PER_TURN));
            }
            w.add_field(here, FieldKind::Bile, 3).unwrap();
            let then = w.elapsed_moves();
            game.replay(&format!("~{key}")).unwrap();
            assert!(game.mission.world.damage_taken() > 0);
            let time = seconds(game.mission.world.elapsed_moves() - then);
            for game in [&game, &reload(&game)] {
                each_screen(game, |language, frame| {
                    assert!(frame.contains(language.text("담즙", "Bile")), "{frame}");
                    let line = language.text(
                        "대기 중단: 추위로 다쳤습니다.",
                        "Wait stopped: the cold hurt you.",
                    );
                    assert!(frame.contains(&format!("{line}  {time} s")), "{frame}");
                });
            }
        }
        let mut old = open(Start {
            campaign_rules: CampaignRules::DeathBlasts,
            hazard: Some((FieldKind::Smoke, 2)),
            ..start(0)
        });
        old.replay("~3").unwrap();
        assert!(old.mission.world.damage_taken() > 0);
        assert_eq!(old.report, None);
        assert!(matches!(old.mission.last, Some((Outcome::Waited, _))));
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
                let screen = Snapshot::new(&game, Status::default(), language).screen;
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
                tr(
                    "시각 미정, 적이 오면 중단",
                    "No set time, stops for enemies",
                ),
                tr("00:15:00, 적이 오면 중단", "00:15:00, stops for enemies"),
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
        let json =
            serde_json::to_value(Snapshot::new(&game, Status::default(), Language::En)).unwrap();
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

    /// `Enemies::new` must ignore a camouflaged monster on a visible tile
    /// while still counting a visible hostile monster.
    #[test]
    fn enemies_new_ignores_hidden_camouflage_monster() {
        let (data, _) = checkout();
        let spec: crt_core::MapSpec = serde_json::from_value(serde_json::json!({
            "rows": vec![".".repeat(15); 15],
            "fill_ter": "t_pavement",
        }))
        .unwrap();
        let mut world =
            crt_core::World::new(spec.build(data).unwrap(), crt_core::Point { x: 7, y: 7 })
                .unwrap();
        world.enable_wave(Wave::CURRENT).unwrap();
        let base = Survivor::new(data);
        world.set_survivor(base).unwrap();
        let mut profile = crt_core::character::CharacterProfile::valley(base, 15);
        profile.stats.perception = 1;
        world.enable_training(&profile).unwrap();
        world.enable_injuries().unwrap();
        world.enable_combat().unwrap();
        world.enable_lifecycle(42).unwrap();
        world
            .enable_senses(crt_core::Calendar::new(0, 12, 14).unwrap())
            .unwrap();
        world
            .spawn_monster(crt_core::Point { x: 9, y: 7 }, "mon_zombie_soldier_camo_2")
            .unwrap();
        assert!(world.can_see(world.monsters()[0].position));
        assert!(!world.can_see_monster(&world.monsters()[0]));
        assert_eq!(Enemies::new(&world).count, 0);
        world
            .spawn_zombie(
                crt_core::Point { x: 8, y: 7 },
                crt_core::ZombieStats {
                    hp: 20,
                    speed: 100,
                    vision_night: 10,
                    melee_dice: 1,
                    melee_dice_sides: 2,
                    attack_cost: 100,
                },
            )
            .unwrap();
        assert!(world.can_see_monster(&world.monsters()[1]));
        assert_eq!(Enemies::new(&world).count, 1);
    }

    /// Checks `LP-BUG-06`: timed waits stop early when a visible non-hostile
    /// NPC takes damage or dies, or when a hostile enters sightline, and report
    /// the interruption instead of sleeping through an ambush.
    #[test]
    fn timed_wait_interrupts_when_visible_npc_is_attacked_or_enemy_enters() {
        let rows = serde_json::json!([
            {"type":"terrain","id":"t_floor","name":"floor","symbol":".","move_cost":2,"flags":["TRANSPARENT"]},
            {"type":"terrain","id":"t_wall","name":"wall","symbol":"#","move_cost":0},
            {"type":"MONSTER_FACTION","name":"","by_mood":""},
            {"type":"MONSTER_FACTION","name":"hunters","by_mood":["human","player"]},
            {"type":"MONSTER","id":"hunter","name":"hunter","default_faction":"hunters","hp":200,
                "speed":100,"attack_cost":100,"aggression":100,"morale":100,"vision_day":40,
                "vision_night":40,"melee_skill":50,"melee_dice":5,"melee_dice_sides":1,
                "flags":["SEES"]},
        ]);
        let data = Box::leak(Box::new(
            crt_core::Catalog::from_json(&rows.to_string()).unwrap(),
        ));
        let comm = crt_core::community::CommunityCatalog::from_json(
            &serde_json::json!([
                {"type": "faction", "id": "free_merchants", "name": "Merchants",
                    "likes_u": 10, "respects_u": 10, "mon_faction": "player"},
                {"type": "npc_class", "id": "scav_class", "name": "Scavenger",
                    "job_description": "scavenger", "bonus_dex": -8},
                {"type": "npc", "id": "scav", "name_unique": "Scav", "class": "scav_class",
                    "faction": "free_merchants"},
            ])
            .to_string(),
        )
        .unwrap();
        let spec: crt_core::MapSpec = serde_json::from_value(serde_json::json!({
            "rows": vec![".".repeat(20); 3], "fill_ter": "t_floor"
        }))
        .unwrap();
        let mut mission = open(start(10_000)).mission;
        let mut w = crt_core::World::new(spec.build(data).unwrap(), Point { x: 0, y: 1 }).unwrap();
        w.enable_wave(Wave::CURRENT).unwrap();
        w.set_survivor(Survivor::new(data)).unwrap();
        w.seed_combat(42);
        w.enable_injuries().unwrap();
        w.enable_combat().unwrap();
        w.enable_lifecycle(42).unwrap();
        w.enable_community(&comm).unwrap();
        w.spawn_npc("scav", Point { x: 1, y: 1 }).unwrap();
        w.spawn_monster(Point { x: 2, y: 1 }, "hunter").unwrap();
        let mut fresh = w.clone();
        mission.world = w;
        let mut game = Session::new(mission);
        let then = game.mission.world.elapsed_moves();
        game.replay("~3").unwrap();
        let waited = game.mission.world.elapsed_moves() - then;
        assert!(waited < u64::from(3600 * MOVES_PER_TURN), "{waited}");
        let msg = game.report.as_ref().expect("wait stop report");
        assert!(
            msg.text(Language::En).starts_with("Wait stopped: "),
            "{}",
            msg.text(Language::En)
        );
        assert!(
            msg.text(Language::Ko).starts_with("대기 중단: "),
            "{}",
            msg.text(Language::Ko)
        );

        // Even when the hostile starts far outside CLOSE range, harming a visible
        // non-hostile neighbor interrupts TimedWatch with Halt::Fight.
        let mut watch = TimedWatch::new(&game.mission.world, '3', false).unwrap();
        let ally_id = game.mission.world.npcs().next().unwrap().id;
        assert!(watch.allies.contains_key(&ally_id));
        let prev_hp = watch.allies[&ally_id];
        let mut snap = serde_json::to_value(game.mission.world.snapshot().unwrap()).unwrap();
        for npc in snap["community"]["npcs"].as_array_mut().unwrap() {
            if npc["id"].as_u64() == Some(u64::from(ally_id)) {
                let next = prev_hp.saturating_sub(1);
                npc["hp"] = serde_json::json!(next);
                if let Some(parts) = npc
                    .pointer_mut("/features/profile/parts")
                    .and_then(|v| v.as_array_mut())
                {
                    if let Some(first) = parts.first_mut() {
                        first["hp"] = serde_json::json!(next);
                    }
                }
            }
        }
        let snap = serde_json::from_value(snap).unwrap();
        fresh.restore_snapshot(&snap, |_| unreachable!()).unwrap();
        assert_eq!(watch.danger(&fresh, |_| true), Some(Halt::Fight));

        // If the tracked ally steps behind a wall and takes damage out of sight,
        // TimedWatch must not leak the unseen injury or falsely halt.
        let walled_spec: crt_core::MapSpec = serde_json::from_value(serde_json::json!({
            "rows": [".#...", ".#...", ".#..."],
            "fill_ter": "t_floor",
            "terrain": {"#": "t_wall"}
        }))
        .unwrap();
        let make_walled = || {
            let mut m =
                crt_core::World::new(walled_spec.build(data).unwrap(), Point { x: 0, y: 1 })
                    .unwrap();
            m.enable_wave(Wave::CURRENT).unwrap();
            m.set_survivor(Survivor::new(data)).unwrap();
            m.seed_combat(42);
            m.enable_injuries().unwrap();
            m.enable_combat().unwrap();
            m.enable_lifecycle(42).unwrap();
            m.enable_community(&comm).unwrap();
            m.spawn_npc("scav", Point { x: 0, y: 0 }).unwrap();
            m
        };
        let hidden_base = make_walled();
        let mut hidden_watch = TimedWatch::new(&hidden_base, '3', false).unwrap();
        let hidden_ally = hidden_base.npcs().next().unwrap().id;
        assert!(hidden_watch.allies.contains_key(&hidden_ally));
        let mut hsnap = serde_json::to_value(hidden_base.snapshot().unwrap()).unwrap();
        for npc in hsnap["community"]["npcs"].as_array_mut().unwrap() {
            if npc["id"].as_u64() == Some(u64::from(hidden_ally)) {
                let next = hidden_watch.allies[&hidden_ally].saturating_sub(1);
                npc["position"] = serde_json::json!({"x": 3, "y": 1});
                npc["hp"] = serde_json::json!(next);
                if let Some(parts) = npc
                    .pointer_mut("/features/profile/parts")
                    .and_then(|v| v.as_array_mut())
                {
                    if let Some(first) = parts.first_mut() {
                        first["hp"] = serde_json::json!(next);
                    }
                }
            }
        }
        let mut hidden_after = make_walled();
        hidden_after
            .restore_snapshot(&serde_json::from_value(hsnap).unwrap(), |_| unreachable!())
            .unwrap();
        assert!(!hidden_after.can_see(Point { x: 3, y: 1 }));
        assert_eq!(hidden_watch.danger(&hidden_after, |_| true), None);
    }
}
