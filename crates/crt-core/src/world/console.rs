//! BN's terminals (`src/computer_session.cpp`): who can read a screen, what it
//! offers and the commands that run without hacking. Mapgen gives the record of
//! a terminal (see [`crate::annotations::Console`]); only what play changed on
//! it is saved.

mod amigara;
mod cascade;
mod commands;
mod elevator;
mod failures;
mod laboratory;
mod security;

use std::collections::BTreeSet;

use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};

pub(super) use self::amigara::AMIGARA_HORROR;
pub(super) use self::cascade::CASCADE_BIRTH;
use self::commands::Effect;
pub use self::commands::Missing;
pub(super) use self::failures::CONSOLE_FAILURE;
use self::laboratory::Station;
use super::{
    features::subsystem::Subsystem, gates, movement::elapsed_at_speed, settlement::index, World,
    MOVES_PER_TURN,
};
use crate::{
    annotations::{Console, ConsoleOption},
    fingerprint::Fingerprint,
    random::Random,
    Cell, Direction, Point,
};

/// Snippet categories that terminals read. The catalog keeps these only.
pub(crate) const TERMINAL_TEXTS: [&str; 15] = [
    LAB_NOTES,
    RADIO_ARCHIVE,
    "amigara1",
    "amigara2",
    "amigara3",
    "amigara4",
    "sr1_mess",
    "sr2_mess",
    "sr3_mess",
    "sr4_mess",
    "scrf_1_mess",
    "scrf_2_1_mess",
    "scrf_2_2_mess",
    "scrf_3_mess",
    "scrf_seal_order",
];
const LAB_NOTES: &str = "lab_notes";
const RADIO_ARCHIVE: &str = "radio_archive";

/// BN blocks a login for 45 minutes at the most.
const LOCKOUT: u64 = 45 * 60 * MOVES_PER_TURN as u64;

/// What play changed on terminals, sorted by zone and square. Untouched ones are
/// not listed.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub(in crate::world) struct Terminals(Vec<Changed>);

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Changed {
    zone: String,
    at: Point,
    /// [`Console::fingerprint`] of the record from mapgen. The places of
    /// options below mean nothing without it.
    record: u64,
    /// Replaces the security of the record. A successful login writes 0.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    security: Option<i32>,
    /// Suspicious commands that succeeded. BN never lowers it.
    #[serde(default, skip_serializing_if = "is_zero")]
    alerts: u32,
    /// Clock in moves. Logging in is refused before it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    blocked_until: Option<u64>,
    /// Places in the record of options whose password was broken.
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    opened: BTreeSet<u16>,
    /// Places of options that BN removed from the menu.
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    spent: BTreeSet<u16>,
}

fn is_zero(number: &u32) -> bool {
    *number == 0
}

impl Changed {
    fn key(&self) -> (&str, u16, u16) {
        (&self.zone, self.at.y, self.at.x)
    }

    fn says_nothing(&self) -> bool {
        self.security.is_none()
            && self.alerts == 0
            && self.blocked_until.is_none()
            && self.opened.is_empty()
            && self.spent.is_empty()
    }
}

impl Terminals {
    fn find(&self, zone: &str, at: Point) -> Result<usize, usize> {
        self.0
            .binary_search_by(|entry| entry.key().cmp(&(zone, at.y, at.x)))
    }

    fn get(&self, zone: &str, at: Point) -> Option<&Changed> {
        self.find(zone, at).ok().map(|index| &self.0[index])
    }
}

/// What the screen shows after a command. It is never saved: BN clears the
/// window after each command, and so does the next action here.
#[derive(Clone, Debug)]
pub struct TerminalPage {
    pub at: Point,
    /// Place of the command in the record.
    pub option: u16,
    pub text: PageText,
    zone: String,
    clock: u64,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum PageText {
    /// A research note. None stands for BN's "No data found."
    Note(Option<String>),
    /// An archive without texts gives an empty one.
    Recording {
        number: u16,
        text: String,
    },
    Fixed(Fixed),
    /// The lines of a command, in Korean and English.
    Lines(Vec<(String, String)>),
}

/// The screens with a text of BN's own.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Fixed {
    Emergency,
    Disconnect,
    Tower,
}

/// A terminal as the survivor sees it.
#[derive(Debug)]
pub struct TerminalView<'w> {
    pub at: Point,
    /// Why the whole terminal cannot be used.
    pub denial: Option<TerminalDenial>,
    pub name: &'w str,
    /// None: BN's general message.
    pub access_denied: Option<&'w str>,
    pub security: i32,
    pub alerts: u32,
    /// Only while the login is blocked.
    pub blocked_until: Option<u64>,
    /// In the order of the record, without the removed ones.
    pub commands: Vec<CommandView<'w>>,
    /// Only the page of this terminal, and only until the next action.
    pub page: Option<&'w TerminalPage>,
    /// The attempt to get past a secured login.
    pub login: Option<HackView>,
}

#[derive(Debug)]
pub struct CommandView<'w> {
    /// Place in the record. It does not change when others are removed.
    pub option: u16,
    pub name: &'w str,
    /// BN id of the command.
    pub action: &'w str,
    /// BN moves, 0 if it cannot run.
    pub cost: u32,
    pub denial: Option<CommandDenial>,
    /// The attempt to get the password, where [`CommandDenial::Password`]
    /// asks for one.
    pub hack: Option<HackView>,
}

/// What an attempt would take. Asking draws no random number.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
pub struct HackView {
    /// With the alerts of the terminal.
    pub security: u64,
    /// BN moves of the attempt alone.
    pub cost: u32,
    /// Even the best dice cannot pass.
    pub hopeless: bool,
    /// Why the attempt is refused before it costs anything.
    pub block: Option<HackBlock>,
    /// Commands of the menu that CRT lacks. Only counted for a login.
    pub idle: u16,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
pub enum HackBlock {
    /// The terminal has a failure that CRT lacks.
    Failure,
    /// The menu has commands, but none of them runs in CRT.
    Commands,
    /// The console of the transcript job has its own login.
    Job,
}

/// What came of an attempt.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
pub enum HackReport {
    /// The login or the password is broken. A command has run.
    Passed(Option<TerminalReport>),
    /// No failure is listed: only the time is gone.
    Refused,
    /// BN's null failure: the terminal is locked and nothing else happens.
    Locked,
    Shutdown,
    Alarm,
    /// How many came. Zero if there was no room.
    Manhacks(u8),
    Secubots(u8),
    /// What each main part lost.
    Shock(u8),
    Insulated,
    /// The fault of a mine answers.
    Amigara,
    Blood(SampleError),
    Data(SampleError),
}

/// What a failure found on the machines around the survivor.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
pub enum SampleError {
    NoMachine,
    Nothing,
    Several,
    WrongItem,
    Empty,
    WrongContent,
    Destroyed,
}

/// In the order in which BN and then CRT check.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TerminalDenial {
    Riding,
    Illiterate,
    Blind,
    Farsighted,
    /// A console without a record.
    Blank,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CommandDenial {
    /// The login is blocked for a while.
    Lockout,
    /// The login needs hacking.
    Login,
    Missing(Missing),
    /// The command needs hacking.
    Password,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
pub enum TerminalReport {
    Doors {
        changed: usize,
    },
    Tolled,
    /// A research note was read. The first alert of a terminal has its own text.
    Research {
        first_alert: bool,
    },
    /// A recording was played.
    Recording {
        alerted: bool,
    },
    /// A fixed screen.
    Screen,
    /// A command that tells on the screen what it did.
    Ran,
}

impl Console {
    /// Identifies what the places of options refer to: the name, the security
    /// and the ordered commands.
    pub fn fingerprint(&self) -> u64 {
        let options: Vec<_> = self
            .options
            .iter()
            .map(|option| (&option.name, &option.action, option.security))
            .collect();
        let mut hash = Fingerprint::new();
        hash.record(&(&self.name, self.security, options))
            .expect("plain data");
        hash.finish()
    }
}

/// The seed of a lab note. BN adds the coordinates of the survivor's submaps,
/// the floor and the alerts: the text changes with each of them.
fn note_seed(zone: &str, section: Option<u64>, player: Point, alerts: u32) -> u64 {
    let mut place = Fingerprint::new();
    place.record(&(zone, section)).expect("plain data");
    let sum = u64::from(player.x / 12) + u64::from(player.y / 12) + u64::from(alerts);
    place.finish().wrapping_add(sum)
}

impl<'a> World<'a> {
    /// The terminals next to the survivor, in the order of [`Direction::ALL`].
    pub fn terminals(&self) -> Vec<TerminalView<'_>> {
        Direction::ALL
            .into_iter()
            .filter_map(|direction| self.player.neighbor(direction))
            .filter_map(|at| self.terminal(at))
            .collect()
    }

    /// The terminal on an adjacent square. A vehicle there takes the place of
    /// the console; anything else on the square does not matter.
    pub fn terminal<'w>(&'w self, at: Point) -> Option<TerminalView<'w>> {
        if !self.in_wave(gates::W_CONSOLE_CORE_FRAME) || !self.console_square(at) {
            return None;
        }
        let record = self.annotated_map()?.console_at(at);
        let denial = self
            .screen_denial()
            .or_else(|| record.is_none().then_some(TerminalDenial::Blank));
        let zone = self.active_zone();
        let state = self
            .features
            .terminals
            .as_deref()
            .and_then(|state| state.get(zone, at));
        let security = state
            .and_then(|state| state.security)
            .or_else(|| record.map(|record| record.security))
            .unwrap_or(0);
        let alerts = state.map_or(0, |state| state.alerts);
        let blocked_until = state
            .and_then(|state| state.blocked_until)
            .filter(|&until| security > 0 && until > self.elapsed_moves);
        let texts = self.has_notes();
        let hacking = self.in_wave(gates::W_CONSOLE_CORE_HACKING);
        let unknown = hacking
            && record.is_some_and(|record| {
                (record.failures.iter()).any(|name| failures::find(self, name).is_none())
            });
        let skill = self.skill("computer");
        let intelligence =
            self.effective_intelligence(self.training().map_or(8, |t| t.stats.intelligence));
        let attempt = move |security: i32, block, idle| {
            let security = security::effective(security, alerts);
            HackView {
                security,
                cost: security::cost(security, skill),
                hopeless: security::hopeless(security, skill, intelligence),
                block,
                idle,
            }
        };
        // The console of the transcript job belongs to the job screen.
        let job = hacking && self.analyzer().is_some_and(|a| a.console == at);
        let command = |(option, entry): (usize, &'w ConsoleOption)| {
            let option = u16::try_from(option).ok()?;
            if state.is_some_and(|state| state.spent.contains(&option)) {
                return None;
            }
            let effect = commands::effect(&entry.action);
            let opened = state.is_some_and(|state| state.opened.contains(&option));
            let password = i64::from(if opened { 0 } else { entry.security });
            let denial = if blocked_until.is_some() {
                Some(CommandDenial::Lockout)
            } else if security > 0 {
                Some(CommandDenial::Login)
            } else if let Some(why) = self.missing_command(effect) {
                Some(CommandDenial::Missing(why))
            } else {
                // Once the alarm is tripped, BN asks for every command.
                (password + i64::from(alerts) > 0).then_some(CommandDenial::Password)
            };
            let hack = (hacking && denial == Some(CommandDenial::Password)).then(|| {
                let password = if opened { 0 } else { entry.security };
                let block = job
                    .then_some(HackBlock::Job)
                    .or(unknown.then_some(HackBlock::Failure));
                attempt(password, block, 0)
            });
            Some(CommandView {
                option,
                name: &entry.name,
                action: &entry.action,
                cost: denial.map_or_else(|| commands::cost(effect, texts), |_| 0),
                denial,
                hack,
            })
        };
        let commands: Vec<_> = record.map_or_else(Vec::new, |record| {
            record
                .options
                .iter()
                .enumerate()
                .filter_map(command)
                .collect()
        });
        let secured = hacking && denial.is_none() && security > 0 && blocked_until.is_none();
        let login = secured.then(|| {
            let idle = commands
                .iter()
                .filter(|c| self.missing_command(commands::effect(c.action)).is_some())
                .count();
            let block = if job {
                Some(HackBlock::Job)
            } else if unknown {
                Some(HackBlock::Failure)
            } else {
                (idle > 0 && idle == commands.len()).then_some(HackBlock::Commands)
            };
            attempt(security, block, u16::try_from(idle).unwrap_or(u16::MAX))
        });
        Some(TerminalView {
            at,
            denial,
            name: record.map_or("", |record| &record.name),
            access_denied: record.and_then(|record| record.access_denied.as_deref()),
            security,
            alerts,
            blocked_until,
            commands,
            page: self.terminal_page.as_deref().filter(|page| {
                page.at == at && page.zone == zone && page.clock == self.elapsed_moves
            }),
            login,
        })
    }

    /// An adjacent console that no vehicle covers, in a game with the site
    /// rules that its doors and rolls need.
    fn console_square(&self, at: Point) -> bool {
        let console = |cell: Cell<'_>| {
            cell.terrain.flags.contains("CONSOLE")
                || cell.furniture.is_some_and(|f| f.flags.contains("CONSOLE"))
        };
        self.settlement_enabled()
            && self.hp > 0
            && Direction::ALL
                .into_iter()
                .any(|d| self.player.neighbor(d) == Some(at))
            && self.map.at(at).is_some_and(console)
            && self.vehicle_at(at).is_none()
    }

    /// BN `game::use_computer`, after the check of the examine action.
    fn screen_denial(&self) -> Option<TerminalDenial> {
        let has_trait =
            |id| self.has_mutation(id) || self.training().is_some_and(|t| t.has_trait(id));
        let wears = |flag: &str| {
            self.worn_armor_ids()
                .filter_map(|id| self.instance(id))
                .any(|item| {
                    self.item_definition(item.kind)
                        .is_some_and(|def| def.flags.contains(flag))
                })
        };
        commands::Reader {
            riding: self.is_riding(),
            illiterate: has_trait("ILLITERATE"),
            blind: has_trait("BLIND")
                || self.eyes_fail()
                || self.bionic_active("bio_blindfold")
                || wears("BLIND"),
            farsighted: self.farsighted() && !self.has_bionic("bio_eye_optic"),
        }
        .denial()
    }

    /// Run the command at place `option` of the terminal on `at`. An error
    /// changes nothing.
    pub fn run_terminal(&mut self, at: Point, option: u16) -> Result<TerminalReport> {
        let view = self.terminal(at).context("no terminal here")?;
        ensure!(view.denial.is_none(), "you cannot use this terminal");
        let command = view
            .commands
            .iter()
            .find(|command| command.option == option)
            .context("no such command")?;
        ensure!(command.denial.is_none(), "this command cannot run");
        let (effect, cost) = (commands::effect(command.action), command.cost);
        let alerts = view.alerts;
        let record = self.console_record(at)?.fingerprint();
        let mut trial = self.clone();
        let (report, text) = trial.perform(at, effect, alerts, record)?;
        // A blast can kill, and the dead spend no time.
        if trial.hp > 0 {
            trial.work(trial.elapsed_cost(cost))?;
        }
        trial.show_page(at, option, text);
        *self = trial;
        Ok(report)
    }

    fn missing_command(&self, effect: &Effect) -> Option<Missing> {
        match effect {
            Effect::Todo(why) => Some(*why),
            Effect::Station(station) if !self.has_console_stations() => {
                Some(station.older_reason())
            }
            Effect::Station(Station::Refuge) if !self.knows_refuge() => {
                Some(Missing::RefugeeCenter)
            }
            Effect::DisarmDoors { .. } | Effect::ReleaseDisarm
                if !self.in_wave(gates::LUA_CONSOLE_DESPAWN) =>
            {
                Some(Missing::Turrets)
            }
            _ => None,
        }
    }

    fn console_record(&self, at: Point) -> Result<&Console> {
        self.annotated_map()
            .and_then(|map| map.console_at(at))
            .context("no terminal here")
    }

    /// What a command does, without its time. `alerts` is the count before it.
    fn perform(
        &mut self,
        at: Point,
        effect: &Effect,
        alerts: u32,
        record: u64,
    ) -> Result<(TerminalReport, Option<PageText>)> {
        let mut alerted = false;
        let mut text = None;
        let report = match effect {
            &Effect::Doors { from, to, radius } => TerminalReport::Doors {
                changed: self.turn_doors(from, to, radius)?,
            },
            &Effect::DisarmDoors {
                from,
                to,
                radius,
                labpass,
            } => {
                if labpass {
                    self.consume_labpass()?;
                }
                self.remove_submap_turrets();
                TerminalReport::Doors {
                    changed: self.turn_doors(from, to, radius)?,
                }
            }
            Effect::ReleaseDisarm => {
                self.remove_submap_turrets();
                self.noise(self.player, 80, self.elapsed_moves);
                TerminalReport::Doors {
                    changed: self.turn_doors("t_reinforced_glass", "t_thconc_floor", 3)?,
                }
            }
            Effect::Toll => {
                self.noise(self.player, 130, self.elapsed_moves);
                TerminalReport::Tolled
            }
            Effect::Research => {
                let notes = self.map.catalog().terminal_texts.get(LAB_NOTES);
                let note = (!notes.is_empty()).then(|| {
                    let section = self.map.section_seed;
                    let seed = note_seed(self.active_zone(), section, self.player, alerts);
                    notes[Random(seed).below(notes.len() as u64) as usize].clone()
                });
                text = Some(PageText::Note(note));
                alerted = true;
                TerminalReport::Research {
                    first_alert: alerts == 0,
                }
            }
            Effect::Archive => {
                // Three draws in this order, with or without a text.
                let rolls = &mut self
                    .settlement
                    .as_mut()
                    .context("missing settlement")?
                    .rolls;
                let number = 1 + rolls.below(9999) as u16;
                let seed = rolls.next();
                alerted = rolls.below(3) == 0;
                let texts = self.map.catalog().terminal_texts.get(RADIO_ARCHIVE);
                let recording = if texts.is_empty() {
                    String::new()
                } else {
                    texts[Random(seed).below(texts.len() as u64) as usize].clone()
                };
                text = Some(PageText::Recording {
                    number,
                    text: recording,
                });
                TerminalReport::Recording { alerted }
            }
            Effect::Text(fixed) => {
                text = Some(PageText::Fixed(*fixed));
                TerminalReport::Screen
            }
            &Effect::Station(station) => {
                let (report, lines) = self.run_station(at, record, station)?;
                text = lines;
                report
            }
            Effect::Todo(_) => unreachable!("a missing command is denied"),
        };
        if alerted {
            self.raise_alert(at, record);
        }
        Ok((report, text))
    }

    fn show_page(&mut self, at: Point, option: u16, text: Option<PageText>) {
        self.terminal_page = text.map(|text| {
            Box::new(TerminalPage {
                at,
                option,
                text,
                zone: self.active_zone().to_owned(),
                clock: self.elapsed_moves,
            })
        });
    }

    /// Try to get past the security of the login. An error changes nothing.
    pub fn hack_terminal(&mut self, at: Point) -> Result<HackReport> {
        self.hack(at, None)
    }

    /// Try to get the password of the command at place `option`, and run it if
    /// that works. An error changes nothing.
    pub fn hack_command(&mut self, at: Point, option: u16) -> Result<HackReport> {
        self.hack(at, Some(option))
    }

    /// BN `computer_session::hack_attempt` and what follows it: the lesson,
    /// then the result, then the time.
    fn hack(&mut self, at: Point, option: Option<u16>) -> Result<HackReport> {
        let view = self.terminal(at).context("no terminal here")?;
        ensure!(view.denial.is_none(), "you cannot use this terminal");
        let (attempt, action) = match option {
            None => (view.login, None),
            Some(option) => {
                let command = view
                    .commands
                    .iter()
                    .find(|command| command.option == option)
                    .context("no such command")?;
                (command.hack, Some(command.action))
            }
        };
        let attempt = attempt.context("nothing to hack here")?;
        ensure!(attempt.block.is_none(), "this terminal cannot be hacked");
        ensure!(
            self.lifecycle_enabled() && self.injuries().is_some(),
            "hacking needs the rules for creatures and injuries"
        );
        let effect = action.map(commands::effect);
        let alerts = view.alerts;
        let record = self.console_record(at)?;
        let fingerprint = record.fingerprint();
        let listed = record.failures.clone();
        // A password with record security 0 is only asked because of alerts.
        let protected = option
            .and_then(|option| record.options.get(usize::from(option)))
            .is_some_and(|entry| entry.security != 0);
        let skill = self.skill("computer");
        let intelligence =
            self.effective_intelligence(self.training().map_or(8, |t| t.stats.intelligence));
        // The price of the row: the pain of a shock does not raise it.
        let speed = self.speed();
        let mut trial = self.clone();
        // One stream for the whole attempt, apart from all other rolls.
        let slot = index(&trial.map, at) as usize;
        let mut rng = trial.lifecycle_rolls(slot, trial.elapsed_moves, b"console_hack");
        let dice = attempt.security.min(security::UNBEATABLE) as u32;
        let passed = Self::computer_access(&mut rng, skill, intelligence, dice);
        trial.practice("computer", security::award(attempt.security, passed), 10);
        let mut moves = attempt.cost;
        let mut page = None;
        let report = if passed {
            match option.zip(effect) {
                None => {
                    trial.changed(at, fingerprint).security = Some(0);
                    HackReport::Passed(None)
                }
                Some((option, effect)) => {
                    if protected {
                        trial.changed(at, fingerprint).opened.insert(option);
                    }
                    let (report, text) = trial.perform(at, effect, alerts, fingerprint)?;
                    moves = moves.saturating_add(commands::cost(effect, trial.has_notes()));
                    page = Some((option, text));
                    HackReport::Passed(Some(report))
                }
            }
        } else if option.is_none() && listed.is_empty() {
            HackReport::Refused
        } else {
            let until = trial.elapsed_moves.saturating_add(LOCKOUT);
            trial.changed(at, fingerprint).blocked_until = Some(until);
            let name = if listed.is_empty() {
                "shutdown"
            } else {
                &listed[rng.below(listed.len() as u64) as usize]
            };
            let rule = failures::find(&trial, name).context("unknown failure")?;
            (rule.run)(&mut trial, &mut rng)?
        };
        // A shock can kill, and the dead spend no time.
        if trial.hp > 0 {
            trial.work(elapsed_at_speed(moves, speed))?;
        }
        if let Some((option, text)) = page {
            trial.show_page(at, option, text);
        }
        *self = trial;
        Ok(report)
    }

    fn has_notes(&self) -> bool {
        !self.map.catalog().terminal_texts.get(LAB_NOTES).is_empty()
    }

    /// BN `translate_radius` around the survivor, not the terminal.
    fn turn_doors(&mut self, from: &str, to: &str, radius: u32) -> Result<usize> {
        let center = self.player;
        let reach = radius as u16;
        let mut doors = Vec::new();
        for y in center.y.saturating_sub(reach)..=center.y.saturating_add(reach) {
            for x in center.x.saturating_sub(reach)..=center.x.saturating_add(reach) {
                let p = Point { x, y };
                if let Some(cell) = self.map.at(p) {
                    if cell.terrain.id == from && commands::within(center, p, radius) {
                        doors.push((p, cell));
                    }
                }
            }
        }
        if !doors.is_empty() {
            let terrain = self.map.catalog().terrain(to).context("missing door")?;
            for &(p, mut cell) in &doors {
                cell.terrain = terrain;
                self.edit_site(p, cell);
            }
        }
        Ok(doors.len())
    }

    /// The saved state of a terminal, made on its first change.
    fn changed(&mut self, at: Point, record: u64) -> &mut Changed {
        let zone = self.active_zone().to_owned();
        let state = self.features.terminals.get_or_insert_with(Default::default);
        let index = state.find(&zone, at).unwrap_or_else(|index| {
            let entry = Changed {
                zone,
                at,
                record,
                security: None,
                alerts: 0,
                blocked_until: None,
                opened: BTreeSet::new(),
                spent: BTreeSet::new(),
            };
            state.0.insert(index, entry);
            index
        });
        &mut state.0[index]
    }

    fn raise_alert(&mut self, at: Point, record: u64) {
        let alerts = &mut self.changed(at, record).alerts;
        *alerts = alerts.saturating_add(1);
    }
}

impl Subsystem for Terminals {
    fn wave() -> u16 {
        gates::W_CONSOLE_CORE_FRAME
    }

    fn validate(&self, world: &World<'_>, _initial: &World<'_>) -> Result<()> {
        ensure!(!self.0.is_empty(), "an empty list of terminals");
        for pair in self.0.windows(2) {
            ensure!(pair[0].key() != pair[1].key(), "a terminal twice");
            ensure!(pair[0].key() < pair[1].key(), "terminals out of order");
        }
        for entry in &self.0 {
            ensure!(!entry.says_nothing(), "a terminal without any change");
            let map = world
                .zone_map(&entry.zone)
                .context("a terminal in an unvisited zone")?;
            // Also on a smashed tile: the record stays, as in BN's submap.
            let record = map
                .placed_console(entry.at)
                .context("no terminal was placed here")?;
            ensure!(
                entry.record == record.fingerprint(),
                "the commands of this terminal changed"
            );
            ensure!(
                match entry.security {
                    None => true,
                    Some(security) => security == 0 && record.security > 0,
                },
                "invalid security of a terminal"
            );
            let count = record.options.len();
            ensure!(
                entry
                    .opened
                    .iter()
                    .chain(&entry.spent)
                    .all(|&place| usize::from(place) < count),
                "no such command of a terminal"
            );
            ensure!(
                entry.opened.is_disjoint(&entry.spent),
                "a command both opened and removed"
            );
            ensure!(
                entry
                    .opened
                    .iter()
                    .all(|&place| record.options[usize::from(place)].security != 0),
                "a command without a password was opened"
            );
            ensure!(
                entry.blocked_until.map_or(true, |until| until
                    <= world.elapsed_moves.saturating_add(LOCKOUT)),
                "a terminal is blocked for too long"
            );
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// BN seeds a note with the sum of the survivor's submap coordinates, the
    /// floor and the alerts. So one step over a border and one more alert give
    /// the same seed, and another zone or floor gives another one.
    #[test]
    fn a_note_seed_follows_the_place_and_the_alerts() {
        let p = |x, y| Point { x, y };
        let seed = note_seed("lab", Some(3), p(11, 7), 0);
        assert_eq!(seed, note_seed("lab", Some(3), p(0, 0), 0));
        assert_eq!(seed + 1, note_seed("lab", Some(3), p(12, 7), 0));
        assert_eq!(seed + 1, note_seed("lab", Some(3), p(11, 7), 1));
        assert_ne!(seed, note_seed("mine", Some(3), p(11, 7), 0));
        assert_ne!(seed, note_seed("lab", Some(4), p(11, 7), 0));
    }

    /// What: terminal lockout validation uses saturating addition so a large
    /// `elapsed_moves` cannot overflow `elapsed_moves + LOCKOUT`.
    /// Why: unchecked addition panics in debug and wraps in release.
    /// How: attach a real console to a world at `elapsed_moves = u64::MAX - 10`
    /// and validate a `Terminals` record with `blocked_until = Some(u64::MAX)`.
    #[test]
    fn console_lockout_validation_saturates_at_u64_max() {
        let data = crate::catalog::checkout::data();
        let spec: crate::MapSpec =
            serde_json::from_value(serde_json::json!({"rows":["."],"fill_ter":"t_floor"})).unwrap();
        let mut w = World::new(spec.build(data).unwrap(), Point { x: 0, y: 0 }).unwrap();
        let record = Console {
            name: "term".into(),
            security: 1,
            ..Console::default()
        };
        let fp = record.fingerprint();
        w.map.annotations.push_for_test(
            Point { x: 0, y: 0 },
            crate::annotations::Note::Console(std::sync::Arc::new(record)),
        );
        w.elapsed_moves = u64::MAX - 10;
        let terminals = Terminals(vec![Changed {
            zone: w.active_zone().to_owned(),
            at: Point { x: 0, y: 0 },
            record: fp,
            security: None,
            alerts: 0,
            blocked_until: Some(u64::MAX),
            opened: BTreeSet::new(),
            spent: BTreeSet::new(),
        }]);
        terminals.validate(&w, &w).unwrap();
    }
}
