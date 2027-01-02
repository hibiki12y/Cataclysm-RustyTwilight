pub(crate) mod alarm;
mod arrest;
mod artifacts;
mod auto_notes;
mod bionic_powers;
mod bn;
pub(crate) use bn::{MapView, ScenarioControls};
mod body;
pub(crate) mod campaign;
mod care;
mod combat;
pub(crate) mod community;
mod news;
pub(crate) use community::deals;
pub(crate) use community::{Accost, ATTACK, DISARM, STEAL};
pub(crate) use community::{AnimalJob, MissionEntry, MissionTab, NativeMissionHint};
pub use community::{CommunityInput, CommunityMenu, CommunityReport};
pub(crate) mod console;
pub(crate) mod containers;
mod crafting;
pub use crafting::CraftMenu;
mod debug_menu;
mod diary;
mod dormant;
pub(crate) mod extraction;
pub(crate) mod gadget_uses;
pub(crate) mod gear;
#[cfg(test)]
pub(crate) mod gear_testing;
#[cfg(test)]
mod gun_power_tests;
pub(crate) mod homestead;
pub(crate) mod tool_uses;
pub use homestead::{
    BuildNews, BuildRow, HomesteadInput, HomesteadMenu, HomesteadReport, TakedownNote,
};
pub(crate) mod interrupt;
pub(crate) mod items;
mod layers;
pub(crate) mod letters;
mod levels;
pub(crate) mod look;
pub(crate) mod messages;
mod minirose;
mod mobility;
pub use mobility::{CompanionChoice, MobilityMenu};
pub(crate) mod options;
mod panel_list;
pub(crate) mod pickup_rules;
mod powers;
pub(crate) use powers::BookLesson;
pub use powers::{PowersMenu, PowersPage, PowersReport};
pub(crate) mod sleep;
mod statistics;
mod tactics;
mod theft;
pub use tactics::{TacticsAction, TacticsMenu, TacticsPage, TacticsReport};
pub(crate) mod panels;
pub(crate) use panels::{MapCursor, PanelDef, PanelMenu};
mod ranged;
pub(crate) mod rest;
pub(crate) mod riding;
mod throws;
pub(crate) mod toolmods;
pub(crate) mod transfer;
pub(crate) mod translocator;
mod turrets;
pub(crate) mod tutorial;
pub(crate) mod unfinished;
pub(crate) mod uses;
mod vehicles;
pub(crate) use vehicles::{devices, install_suffix, VehiclePlan, CONTROLS, INSPECTION};
pub use vehicles::{VehicleFeedback, VehicleInput, VehicleMenu};
mod zones;

pub(crate) use combat::CombatPage;
pub(crate) use items::{asks_before_undressing, Answer, GearChoice, Tie, PICKUP_PAGE};
pub use items::{ItemMenu, PowerMode, Sort};
pub use ranged::AimCursor;

use anyhow::{bail, ensure, Context, Result};
use crt_core::character::{MoraleSource, Training};
use crt_core::{
    vehicles::{DoorRefusal, SeatRefusal},
    Action, BodyPart, Direction, DropNote, Item, Outcome, PickupGear, Point, World,
};

use crate::{
    client::{Question, Refused},
    messages::{Message, Told},
    mission::Mission,
    view::marks::Tone,
};

/// What a drop put down, its kind and the line about it in the log.
type EarlierDrop = (DropNote, Item, Message);

/// The causes of the mood that the smallest screen shows at the least: five
/// rows, one of them for what else there is.
const MOOD_LEAST_SHOWN: usize = 4;

/// Every list that the shared list screen can show. A new list is its own
/// file, its `mod` line above and one line in `panel_list.rs`.
#[cfg(not(test))]
pub(crate) const PANELS: &[&PanelDef] =
    &joined::<_, { panel_list::PANELS.len() + 1 }>(panel_list::PANELS, &[&vehicles::CONTROLS]);
/// The same, and then the entries that only tests have.
#[cfg(test)]
pub(crate) const PANELS: &[&PanelDef] = &joined::<_, { panel_list::PANELS.len() + 3 }>(
    panel_list::PANELS,
    &[
        &vehicles::CONTROLS,
        &panels::tests::SAMPLE,
        &panels::tests::WAVE,
    ],
);

/// `list` and then `more`. Entries that only tests have stay out of the files
/// that list the others.
const fn joined<T: Copy, const N: usize>(list: &[T], more: &[T]) -> [T; N] {
    assert!(list.len() + more.len() == N);
    let mut all = [more[0]; N];
    let mut i = 0;
    while i < N {
        all[i] = if i < list.len() {
            list[i]
        } else {
            more[i - list.len()]
        };
        i += 1;
    }
    all
}

/// A complete, deterministic run through the northern corridor.
const TO_BATTERY: &str = "dd wwwww wwwww";
const TO_RELAY: &str = "dddddd dddddd dddddd";

/// Old recordings can differ from live keys. A recorded door command
/// includes its direction and a recorded alarm zero cancels the alarm.
enum KeyOrigin {
    Player,
    Replay,
}

#[derive(Default, Clone, Copy, Debug, Eq, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Mode {
    #[default]
    Move,
    Rest,
    Character,
    Crafting,
    Homestead,
    Community,
    Mobility,
    Vehicle,
    Powers,
    Tactics,
    Weather,
    Open,
    Close,
    Reach,
    Treat,
    Combat,
    Aim,
    Overmap,
    Inventory,
    Nearby,
    Carried,
    /// A list of `PANELS`. The menu names it.
    Panel,
}

/// Display, live keys and replay all use the same six main HP pools.
pub(crate) fn treatment_choices() -> impl Iterator<Item = (char, BodyPart)> {
    ('1'..='6').zip(BodyPart::MAIN)
}

impl Mode {
    pub fn item_list(self) -> bool {
        matches!(self, Self::Nearby | Self::Carried)
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) enum Notice {
    Saved,
    SaveFailed,
    /// The words that a save kept, see `Session::announce`.
    Kept(crate::messages::Message),
    MaskPrepared {
        worn: bool,
    },
    /// A gun cleaning tool with no gun to clean or mend.
    NoGunToClean,
    DogWhistle {
        responded: usize,
    },
    PetLeash(crt_core::LeashAction),
    PetBag(crt_core::PetBagAction),
    PetStash {
        stored: usize,
        skipped: usize,
    },
    PetStashProgress(crt_core::PetStashReport),
    PetStashCancelled,
    AnimalWork(crt_core::AnimalWorkReport),
    AnimalWorkCancelled,
    /// The survivor gave up a craft. `spilled`: its liquids are lost.
    CraftAbandoned {
        spilled: bool,
    },
    BuildAbandoned,
    MechBattery(crt_core::MechAction),
    RobotCard(crt_core::RobotCard),
    BotPayment(crt_core::BotPayment),
    RobotDeployed(crt_core::DeployedRobot),
    RobotBlocked,
    /// The revert item left on the robot's square.
    RobotShutdown {
        item: crt_core::Item,
    },
    /// The ammo that moved into or out of a robot.
    RobotAmmo {
        item: crt_core::Item,
        count: u32,
        unloaded: bool,
    },
    /// BN's reason when nothing can be loaded.
    RobotAmmoRefused {
        full: bool,
    },
    PetArmor(crt_core::PetArmorAction),
    PetMeal(crt_core::PetFeedingOutcome),
    PetPlay(crt_core::PetPlayReport),
    PetTraining(crt_core::PetTrainingReport),
    PetRenamed,
    PetPushed {
        moved: bool,
    },
    PetOrders {
        docile: bool,
    },
    SectorGate,
    /// A burning fuse keeps the survivor on this map and this floor.
    FuseHolds,
}

/// Keep live input, generated routes and serialized actions on the same bindings.
const GEAR_KEYS: [(char, Item); 5] = [
    ('e', Item::Bat),
    ('t', Item::Cudgel),
    ('z', Item::Flail),
    ('v', Item::Jacket),
    ('x', Item::Kevlar),
];

pub(crate) fn gear_for_key(key: char) -> Option<Item> {
    GEAR_KEYS
        .into_iter()
        .find_map(|(k, item)| (key == k).then_some(item))
}

pub(crate) fn gear_key(item: Item) -> char {
    if matches!(item, Item::Dynamic(_)) {
        return '=';
    }
    GEAR_KEYS
        .into_iter()
        .find_map(|(key, i)| (i == item).then_some(key))
        .expect("equipment requires a control key")
}

pub(crate) fn step_key(direction: Direction) -> char {
    use Direction::*;
    match direction {
        North => '8',
        NorthEast => '9',
        East => '6',
        SouthEast => '3',
        South => '2',
        SouthWest => '1',
        West => '4',
        NorthWest => '7',
    }
}

pub(crate) fn direction_for_key(key: char) -> Option<Direction> {
    use Direction::*;
    Some(match key {
        'w' | 'k' | '8' => North,
        'u' | '9' => NorthEast,
        'd' | 'l' | '6' => East,
        'n' | '3' => SouthEast,
        's' | 'j' | '2' => South,
        'b' | '1' => SouthWest,
        'a' | 'h' | '4' => West,
        'y' | '7' => NorthWest,
        _ => return None,
    })
}

const COMMAND_TAIL: usize = 128 * 1024;

/// Direct checkpoints keep a diagnostic suffix. Never emit a partial part id
/// whose literal letters could be mistaken for commands during validation.
/// The same holds for the record of a list.
fn history_offset(commands: &str) -> usize {
    let offset = commands.len().saturating_sub(COMMAND_TAIL);
    let offset = panels::record::boundary(commands, offset);
    let Some(start) = commands[..offset].rfind('$') else {
        return offset;
    };
    if let Some(tail) = install_suffix(&commands[start + 1..]) {
        offset.max(commands.len() - tail.len())
    } else {
        offset
    }
}

/// How often the pace changed at the end of the record without another action
/// in between. In `;12!` the key eats item 12.
fn pace_changes(commands: &str) -> usize {
    let rest = commands.trim_end_matches('!');
    let list = rest.trim_end_matches(|ch: char| ch.is_ascii_digit());
    let eaten = list.len() < rest.len() && list.ends_with([',', ';']);
    (commands.len() - rest.len()).saturating_sub(eaten.into())
}

/// BN `skill_display_type`, in the order of its data file.
pub(crate) const SKILL_GROUPS: [&str; 5] = [
    "display_melee",
    "display_ranged",
    "display_crafting",
    "display_interaction",
    "display_social",
];

/// Untranslated texts from the character data of a scenario world.
#[derive(Default)]
pub(crate) struct CharacterNotes {
    pub skills: Vec<SheetSkill>,
    /// The scenario description, BN's first message of a new game.
    pub intro: Option<String>,
}

/// What the character screen knows of a skill besides its level.
pub(crate) struct SheetSkill {
    pub id: String,
    /// Index in [`SKILL_GROUPS`], or its length for another group.
    pub group: usize,
    /// Untranslated.
    pub description: String,
}

/// The terminal and headless replays share the same key-to-action mapping.
pub struct Session<'a> {
    pub(crate) initial: Mission<'a>,
    /// Cached `checkpoint::rules` hash for immutable `self.initial`.
    pub(crate) initial_rules: std::sync::OnceLock<u64>,
    /// The catalog order is stable even while a level-zero skill gains practice.
    character_notes: std::sync::OnceLock<CharacterNotes>,
    pub mission: Mission<'a>,
    pub mode: Mode,
    pub combat_page: usize,
    pub crafting: CraftMenu,
    pub homestead: HomesteadMenu,
    pub community: CommunityMenu,
    pub mobility: MobilityMenu,
    pub vehicle: VehicleMenu,
    pub powers: PowersMenu,
    pub tactics: TacticsMenu,
    pub character_page: usize,
    /// The length of the history when a change of pace last ended a haul.
    haul_ended: usize,
    pub character_offset: usize,
    pub aim: Option<AimCursor>,
    pub menu: ItemMenu,
    pub guide: bool,
    pub guide_exit: Option<Direction>,
    pub guide_stair: Option<crt_core::Point>,
    /// Transient cache of recent `Guide` routes. Never saved.
    pub(crate) guide_cache: std::sync::Mutex<Vec<crate::view::valley::CachedGuide>>,
    /// Consent applies only to the current landing and is never checkpointed.
    pub(crate) stair_push: Option<(crt_core::overmap::Vertical, crt_core::NativeStairPush)>,
    /// Confirmation for unpaired one-way stairs/ladders (`#477`). Never saved.
    pub(crate) stair_one_way: Option<(crt_core::overmap::Vertical, [i32; 3])>,
    /// The question before a theft, with the name of the owner. Never saved.
    pub(crate) theft: Option<(theft::Held, [String; 2])>,
    /// The answer that the action under way records.
    theft_answer: Option<char>,
    pub sleeping: bool,
    /// The wait menu shows the hours of the alarm clock.
    pub alarm_menu: bool,
    /// An imported wait recorded before close enemies could leave a question.
    replay_stops_wait: bool,
    /// The treatment screen applies carried disinfectant instead of bandages.
    pub treat_disinfect: bool,
    pub(crate) notice: Option<Notice>,
    /// The last command of a front end was refused. The inner value is what the
    /// notice row says, unless the session has answered itself. Never saved.
    pub(crate) refused: Option<Option<Refused>>,
    /// Asked by the client layer alone. A replay never asks, and neither the
    /// recorded keys nor a save know about it.
    pub(crate) question: Option<Question>,
    /// How far the player is in the tutorial. A campaign has none.
    pub(crate) course: Option<crate::mission::tutorial::Course>,
    /// The state of the open list. Read it with `Session::panel`, because an
    /// old one stays here after the list is closed.
    panel: PanelMenu,
    /// What the last recorded action told the player, if it used `tell`.
    pub(crate) report: Option<crate::messages::Message>,
    /// When the last recorded action began and ended, in moves of the world.
    /// Read the first with [`Session::action_start`].
    began: u64,
    ended: u64,
    /// BN `Character::movecounter`: moves spent by the last action. Not saved.
    moves_spent: u32,
    /// The same for `announce`. It outlives the notice on the screen.
    pub(crate) announced: Option<crate::messages::Message>,
    /// The latest messages for the message list.
    pub(crate) history: crate::messages::History,
    /// Safe mode toggle, ignored monsters, and rules.
    pub(crate) safe_mode: crate::safe_mode::SafeMode,
    pub(crate) scenario_controls: ScenarioControls,
    /// Counts recorded actions. A client uses it to play an event once. It
    /// never goes down and is not saved.
    action: u64,
    /// The next drop belongs to the one before it, as BN drops all marked
    /// items at once. Never saved: only [`Session::act`] reads it.
    pub(super) together: bool,
    /// The line of the log that the last action continues.
    pub(crate) continued: Option<crate::messages::Message>,
    // Retain state changes (including free drops) and one failed attempt for the status line.
    commands: String,
    committed: usize,
    /// A failed pre-v0.13.4 pickup that would now try to equip armor.
    pub(crate) legacy_pickup: Option<u64>,
    /// A recorded bedtime choice predating the first danger question.
    replay_stops_sleep: bool,
    /// Directory next to the save where diary exports are written. Never saved.
    export_dir: Option<std::path::PathBuf>,
    /// Active UI language for client-side exports. Never saved.
    export_language: crate::view::Language,
    /// Player-written overmap notes saved in the checkpoint when non-empty.
    pub(crate) map_notes: crate::map_notes::MapNotes,
    pub(crate) note_watch: crate::map_notes::auto::NoteWatch,
    /// Inspection starts at the survivor each time the overmap is opened.
    pub(crate) overmap_cursor: Option<[i32; 3]>,
    /// Transient browsing state, never a part of a checkpoint or replay.
    pub(crate) overmap_search: Option<Box<crate::map_notes::MapSearch>>,
    /// Private travel previews are discarded on exit and are never saved.
    pub(crate) map_travel: crate::map_notes::MapTravel,
    /// Private inspection must not move a spectator onto a search result or note.
    public_overmap_center: Option<[i32; 3]>,
    /// BN's custom waypoint survives closing the map, but is never saved.
    pub(crate) overmap_waypoint: Option<[i32; 3]>,
    pub(crate) overmap_fast: bool,
    /// Session preference for the overmap’s default inspection floor.
    overmap_surface: bool,
    /// BN's overmap scale (4, 8, 16, 32 or 64), independent of the gameplay camera.
    pub(crate) overmap_zoom: u8,
    /// Active multi-region overmap auto-travel route.
    pub(crate) overmap_route: Option<campaign::route::OvermapRoute>,
}

impl<'a> Session<'a> {
    pub fn new(mission: Mission<'a>) -> Self {
        let now = mission.world.elapsed_moves();
        let safe_mode = crate::safe_mode::SafeMode::at_start(&mission);
        let course = mission.tutorial();
        let course = course.map(crate::mission::tutorial::Course::new);
        let mut session = Self {
            initial: mission.clone(),
            initial_rules: std::sync::OnceLock::new(),
            character_notes: std::sync::OnceLock::new(),
            mission,
            mode: Mode::Move,
            combat_page: 0,
            crafting: CraftMenu::default(),
            homestead: HomesteadMenu::default(),
            community: CommunityMenu::default(),
            mobility: MobilityMenu::default(),
            vehicle: VehicleMenu::default(),
            powers: PowersMenu::default(),
            tactics: TacticsMenu::default(),
            character_page: 0,
            haul_ended: 0,
            character_offset: 0,
            aim: None,
            menu: ItemMenu::default(),
            guide: false,
            guide_exit: None,
            guide_stair: None,
            guide_cache: Default::default(),
            stair_push: None,
            stair_one_way: None,
            theft: None,
            theft_answer: None,
            sleeping: false,
            alarm_menu: false,
            replay_stops_wait: false,
            treat_disinfect: false,
            notice: None,
            refused: None,
            question: None,
            course,
            panel: PanelMenu::default(),
            report: None,
            began: now,
            ended: now,
            moves_spent: 0,
            announced: None,
            history: Default::default(),
            safe_mode,
            scenario_controls: Default::default(),
            action: 0,
            together: false,
            continued: None,
            commands: String::new(),
            committed: 0,
            legacy_pickup: None,
            replay_stops_sleep: false,
            export_dir: None,
            export_language: crate::view::Language::Ko,
            map_notes: Default::default(),
            note_watch: Default::default(),
            overmap_cursor: None,
            overmap_search: None,
            map_travel: Default::default(),
            public_overmap_center: None,
            overmap_waypoint: None,
            overmap_fast: false,
            overmap_surface: false,
            overmap_zoom: 16,
            overmap_route: None,
        };
        session.observe_scenario_edges();
        session.note_watch = crate::map_notes::auto::NoteWatch::new(&session.mission);
        session.note_start();
        let opened = session.resume_sleep_question();
        debug_assert!(opened.is_ok(), "the question of sleep is a panel");
        let opened = session.arrest_order();
        debug_assert!(opened.is_ok(), "the order of arrest is a panel");
        session.tell_tumbled();
        session
    }

    /// A start says which gear found no room. A save keeps the message.
    fn tell_tumbled(&mut self) {
        if let Some(message) = crate::view::messages::tumbled(&self.mission) {
            self.observe_message(message);
        }
    }

    pub(crate) fn set_export_dir(&mut self, dir: Option<&std::path::Path>) {
        self.export_dir = dir
            .filter(|p| !p.as_os_str().is_empty())
            .map(std::path::Path::to_path_buf);
    }

    pub(crate) fn export_dir(&self) -> Option<&std::path::Path> {
        self.export_dir.as_deref()
    }

    pub(crate) fn set_export_language(&mut self, language: crate::view::Language) {
        self.export_language = language;
    }

    pub(crate) fn export_language(&self) -> crate::view::Language {
        self.export_language
    }

    pub fn commands(&self) -> &str {
        &self.commands
    }

    /// A direct save needs the last successful boundary so the next action
    /// can replace failed feedback. Retain a bounded tail for diagnostics.
    pub(crate) fn recent_commands(&self) -> (&str, usize) {
        let offset = history_offset(&self.commands[..self.committed]);
        (&self.commands[offset..], self.committed - offset)
    }

    /// Rises with every recorded action.
    pub(crate) fn action_number(&self) -> u64 {
        self.action
    }

    /// When the last action began. An action with a report of its own leaves
    /// no outcome in `Mission::last`, so its time is kept here.
    pub(crate) fn action_start(&self) -> u64 {
        self.mission.last.map_or(self.began, |(_, cost)| {
            self.mission.world.elapsed_moves().saturating_sub(cost)
        })
    }

    /// BN `Character::movecounter`, 0 after a load.
    pub(crate) fn moves_spent(&self) -> u32 {
        self.moves_spent
    }

    /// `game::handle_action` counts what the key itself was charged. An
    /// activity is paid later, turn by turn, and leaves the counter at 0.
    fn count_moves(&self) -> u32 {
        let activity = self.mission.last.is_some_and(|(outcome, _)| {
            matches!(
                outcome,
                Outcome::PickedUp(_)
                    | Outcome::Dropped(_)
                    | Outcome::Reloaded
                    | Outcome::Bandaged
                    | Outcome::Aimed
                    | Outcome::Fired
                    | Outcome::Misfire
                    | Outcome::Thrown
                    | Outcome::GunModInstalled(_)
                    | Outcome::GunModFailed(_)
                    | Outcome::Slept
            )
        });
        if activity || self.ended == self.began {
            0
        } else {
            self.mission.world.moves_charged()
        }
    }

    /// A crossing or the wheel is paid as time. Count it as the moves of the
    /// key, which BN charges at once.
    pub(crate) fn count_elapsed(&mut self) {
        let speed = u64::from(self.mission.world.speed());
        let moves = (self.ended - self.began) * speed / u64::from(crt_core::MOVES_PER_TURN);
        self.moves_spent = u32::try_from(moves).unwrap_or(u32::MAX);
    }

    /// The time runs on from here after a load or a restart.
    pub(crate) fn resume_clock(&mut self, began: Option<u64>) {
        self.moves_spent = 0;
        self.ended = self.mission.world.elapsed_moves();
        self.began = began.unwrap_or(self.ended);
    }

    /// A loaded game goes on counting where the replaced one stopped.
    pub(crate) fn continue_from(&mut self, action: u64) {
        self.action = self.action.max(action);
    }

    pub(crate) fn restore_commands(&mut self, commands: &str, committed: usize) -> Result<()> {
        ensure!(
            commands.is_ascii()
                && committed <= commands.len()
                && committed <= COMMAND_TAIL
                // The next action cuts the history here.
                && panels::record::boundary(commands, committed) == committed
                && commands.len() - committed <= 1024,
            "invalid saved command boundary"
        );
        self.commands = commands.to_owned();
        self.committed = if self.pending_door_setting(&commands[committed..]) {
            commands.len()
        } else {
            committed
        };
        // A haul may have ended at any change of pace before the save, and
        // the game does not tell which. Keep all of those changes.
        let hauls = crt_core::gates::UI_ADVANCED_INVENTORY;
        self.haul_ended = if self.mission.world.in_wave(hauls) {
            self.committed
        } else {
            0
        };
        Ok(())
    }

    /// Record an action with a result of its own.
    fn commit_commands(&mut self) {
        self.commit(Told::Result);
    }

    /// Record a setting. It takes no time, and `mission.last` or a report may
    /// still be those of the action before it.
    fn commit_setting(&mut self) {
        self.commit(Told::Setting);
    }

    fn observe_scenario_edges(&mut self) {
        if let Some(maps) = self.mission.scenario_maps() {
            self.mission.world.update_scenario_neighborhood(maps);
        }
    }

    fn commit(&mut self, told: Told) {
        self.observe_scenario_edges();
        self.write_auto_notes();
        // Construction or destruction can remove the selected stair.
        if self.guide_stair.is_some_and(|p| !self.known_stair(p)) {
            self.guide_stair = None;
            self.guide = false;
        }
        // Older action-only files are limited to 1 MiB and must be compared
        // verbatim on upgrade. Trim longer live histories in blocks.
        if self.commands.len() > 1024 * 1024 {
            let trimmed = history_offset(&self.commands);
            self.commands.drain(..trimmed);
            self.haul_ended = self.haul_ended.saturating_sub(trimmed);
        }
        self.committed = self.commands.len();
        self.report = None;
        self.began = std::mem::replace(&mut self.ended, self.mission.world.elapsed_moves());
        self.moves_spent = match told {
            Told::Result => self.count_moves(),
            Told::Setting | Told::Pace { .. } => 0,
        };
        self.announced = None;
        self.history.expect(told);
        self.action += 1;
    }

    /// The reason under a menu for its last refusal is not part of a save.
    /// Take it off, so that a resumed game shows the same screen.
    pub(crate) fn forget_refusals(&mut self) {
        for flag in self.blocked_flags() {
            *flag = false;
        }
    }

    /// The menus that keep a reason for their last refusal.
    pub(crate) fn blocked_flags(&mut self) -> [&mut bool; 6] {
        [
            &mut self.tactics.blocked,
            &mut self.community.blocked,
            &mut self.homestead.blocked,
            &mut self.vehicle.blocked,
            &mut self.powers.blocked,
            &mut self.mobility.blocked,
        ]
    }

    /// A crossing is a mission operation shared by two maps. On a rejected
    /// attempt keep the previous command and show the gate on the live HUD.
    fn travel(&mut self, key: char) -> Result<()> {
        if self.mission.phase.finished() {
            return Ok(());
        }
        let before = self.mission.world.elapsed_moves();
        if let Err(error) = self.mission.travel(key == '>') {
            let fuse = !self.mission.world.active_explosives().is_empty();
            self.notice = Some(if fuse {
                Notice::FuseHolds
            } else {
                Notice::SectorGate
            });
            return Err(error);
        }
        if self.mission.world.elapsed_moves() > before {
            self.legacy_pickup = None;
            self.commands.truncate(self.committed);
            self.commands.push(key);
            self.commit_commands();
            self.count_elapsed();
        }
        Ok(())
    }

    /// The drop just before another one there, if BN tells both in one sentence: on
    /// the same square and in the same turn. The log must still end with it.
    fn earlier_drop(&self, position: Point) -> Option<EarlierDrop> {
        let world = &self.mission.world;
        let Some((Outcome::Dropped(kind), _)) = self.mission.last else {
            return None;
        };
        let note = world.last_drop().filter(|note| {
            let turn = note.began + u64::from(crt_core::MOVES_PER_TURN);
            note.at == position && world.elapsed_moves() < turn
        })?;
        let (_, last) = self.history.rows().next()?;
        let told = crate::view::messages::both(last.message.tone(), |view| {
            Some(view.dropped(&self.mission, kind, Some(note)))
        });
        told.filter(|told| *told == last.message)
            .map(|line| (note, kind, line))
    }

    /// Tell the last drop in one sentence with the one before it.
    fn join_drop(&mut self, earlier: Option<EarlierDrop>) {
        if let (Some((note, kind, line)), Some((Outcome::Dropped(last), _))) =
            (earlier, self.mission.last)
        {
            self.mission.world.join_last_drop(note, kind == last);
            self.continued = Some(line);
        }
    }

    fn act(&mut self, key: char, action: Action) {
        if !self.may_take(key, action) {
            return;
        }
        let mode = self.mode;
        let alarm = self.alarm_menu;
        #[cfg(feature = "lua")]
        let answer = self
            .menu
            .pending_callback(&self.mission.world, mode)
            .map(|(_, _, yes)| if yes { 'y' } else { 'n' });
        self.cancel();
        if self.mission.phase.finished() {
            return;
        }
        self.legacy_pickup = None;
        let earlier = std::mem::take(&mut self.together)
            .then_some(action)
            .and_then(|action| match action {
                Action::Drop { position, .. } | Action::DropCharges { position, .. } => {
                    self.earlier_drop(position)
                }
                _ => None,
            });
        // A failed attempt replaces the report as well.
        self.report = None;
        self.announced = None;
        self.commands.truncate(self.committed);
        if earlier.is_some() {
            self.commands.push('*');
        }
        match action {
            Action::Open(_) | Action::OpenHere => self.commands.push('o'),
            Action::Close(_) => self.commands.push('c'),
            Action::Reach(_) => self.commands.push('/'),
            Action::Treat(_) => self.commands.push('f'),
            Action::Aim(target)
            | Action::AimedShot { target, .. }
            | Action::AimedShotAtResident { target, .. }
            | Action::Shoot(target) => {
                AimCursor {
                    target,
                    thrown: None,
                    reach: false,
                    offset: None,
                }
                .write_selection(&self.mission.world, &mut self.commands);
                // A blocked shot may be the last command in an older save.
                // Only a new, explicitly confirmed aimed shot gets this mark.
                if matches!(action, Action::AimedShotAtResident { .. }) {
                    self.commands.push('!');
                }
            }
            Action::Throw { id, target } => AimCursor {
                target,
                thrown: Some(id),
                reach: false,
                offset: None,
            }
            .write_selection(&self.mission.world, &mut self.commands),
            Action::ReachAt { target, .. } => AimCursor {
                target,
                thrown: None,
                reach: true,
                offset: None,
            }
            .write_selection(&self.mission.world, &mut self.commands),
            Action::ReachOffset { offset, .. } => AimCursor {
                target: self.mission.world.player(),
                thrown: None,
                reach: true,
                offset: Some(offset),
            }
            .write_selection(&self.mission.world, &mut self.commands),
            Action::Pickup(id) | Action::EquipPickup(id, _) => {
                self.commands.push_str(&format!(",{id}"))
            }
            Action::Consume(id) => {
                let list = if mode == Mode::Carried { ';' } else { ',' };
                self.commands.push_str(&format!("{list}{id}"));
            }
            // `!` opens the question and the key that follows answers it.
            Action::ConsumeAnyway(id) => {
                let list = if mode == Mode::Carried { ';' } else { ',' };
                self.commands.push_str(&format!("{list}{id}!"));
            }
            Action::Sleep(_) => self.commands.push_str(if alarm { "~za" } else { "~z" }),
            Action::Charge { id, amount } | Action::Discharge { id, amount } => {
                let binding = if matches!(action, Action::Charge { .. }) {
                    'c'
                } else {
                    'u'
                };
                self.commands.push_str(&format!(";{id}{binding}"));
                if amount != u32::MAX {
                    self.commands.push_str(&amount.to_string());
                }
            }
            Action::Pour { from, to } => {
                // The destination can be on either list. Reopen the source's list.
                let list = if mode == Mode::Carried { ';' } else { ',' };
                self.commands.push_str(&format!("{list}{from}f{to}"));
            }
            Action::RemoveGunMod(id) => {
                let weapon = self.mission.world.weapon_instance().expect("wielded gun");
                self.commands.push_str(&format!(";{weapon}g{id}"));
            }
            Action::InstallWithKit(id, _)
            | Action::InstallGunMod(id)
            | Action::ToggleInstance(id)
            | Action::Wield(id)
            | Action::Wear(id)
            | Action::SetShieldSide(id, _) => self.commands.push_str(&format!(";{id}")),
            Action::Drop { id, count, .. } => {
                self.commands.push_str(&format!(";{id}*{count}"));
                if key != '.' {
                    self.commands.push('d');
                }
            }
            Action::DropCharges { id, count, .. } => {
                self.commands.push_str(&format!(";{id}*{count}p"));
            }
            _ => {}
        }
        self.commands.push(key);
        #[cfg(feature = "lua")]
        if let Some(answer) = answer {
            self.commands.push(answer);
        }
        let theft_answer = self.theft_answer.take();
        if let Some(answer) = theft_answer {
            self.commands.push(answer);
            // "Never" only settles what to do from now on.
            if answer == 'v' {
                self.commit_setting();
                return;
            }
        }
        // Paid aiming leaves the live sight open. Close it in the action
        // history so every following action starts in ordinary movement mode.
        if matches!(action, Action::Aim(_)) {
            self.commands.push('*');
        }
        if let Action::Sleep(moves) = action {
            self.start_sleep(moves);
        } else {
            self.mission.apply(action);
        }
        self.join_drop(earlier);
        if let Some((outcome, cost)) = self.mission.last {
            if matches!(outcome, Outcome::Running | Outcome::Walking) {
                // Between paid actions, three successful toggles are equivalent to one.
                // Keep a pair when the last message reports a return to the original pace.
                // The change that ended a haul must stay in the history.
                if self.mission.world.haul_report().is_some_and(|r| r.stopped) {
                    self.haul_ended = self.commands.len();
                }
                let changes = pace_changes(&self.commands);
                if changes > 2 && self.haul_ended <= self.commands.len() - 2 {
                    self.commands.truncate(self.commands.len() - 2);
                }
                self.commit(Told::Pace { again: changes > 1 });
                return;
            }
            // The pickup before a use takes no moves.
            let for_use = matches!(action, Action::EquipPickup(_, PickupGear::Use))
                && matches!(
                    outcome,
                    Outcome::PickedUp(_) | Outcome::Wielded(_) | Outcome::Worn(_)
                );
            let record_result = cost != 0
                || for_use
                || matches!(
                    outcome,
                    Outcome::Dropped(_)
                        | Outcome::GunModInstalled(_)
                        | Outcome::GunModRemoved(_)
                        | Outcome::GunModFailed(_)
                );
            // Always survives a refused action. Commit the setting before
            // reporting the refusal, since a commit clears the old report.
            if !record_result && theft_answer == Some('a') {
                self.commit_setting();
            }
            let nudge = if matches!(action, Action::Close(_)) {
                self.door_nudge_message()
            } else {
                None
            };
            let mut warning = None;
            if outcome == Outcome::Blocked {
                if let Some(message) = nudge {
                    self.observe_message(message);
                    return;
                }
                warning = door_warning(&self.mission.world, action)
                    .or_else(|| friend_warning(&self.mission.world, action))
                    .or_else(|| seat_warning(&self.mission.world, action))
                    .or_else(|| vehicles::grab::warning(&self.mission.world))
                    .or_else(|| vehicles::furniture::ally_warning(&self.mission.world, action));
            }
            let dragged = vehicles::furniture::report(&mut self.mission.world, outcome);
            // A commit clears the old report, so a try that took time tells
            // its reason after it.
            if record_result {
                self.commit_commands();
            }
            if let Some(message) = nudge.or(dragged).or(warning) {
                self.tell(message);
            }
            if record_result {
                self.tell_rolled();
            }
        }
    }

    /// Replay the same actions used to determine the time budget.
    pub fn solution(&self) -> String {
        let Some(valley) = &self.initial.valley else {
            let pickup = if self.initial.world.manual_pickup() {
                ",1. "
            } else {
                ""
            };
            return format!("{TO_BATTERY} {pickup}{TO_RELAY}");
        };
        let mut keys = String::with_capacity(valley.solution.len());
        for &action in &valley.solution {
            let key = match action {
                Action::Step(d) => step_key(d),
                Action::Open(d) => {
                    keys.push('o');
                    step_key(d)
                }
                Action::OpenHere => {
                    keys.push('o');
                    '.'
                }
                Action::Close(d) => {
                    keys.push('c');
                    step_key(d)
                }
                Action::Reach(d) => {
                    keys.push('/');
                    step_key(d)
                }
                Action::Wait => '5',
                Action::ToggleRun => '!',
                Action::ToggleLight => '^',
                Action::Shout => '&',
                Action::Bandage => 'f',
                Action::Reload => ':',
                Action::Unload => '-',
                Action::Treat(part) => {
                    keys.push('f');
                    treatment_choices()
                        .find(|&(_, candidate)| part.main() == candidate)
                        .expect("body part has a treatment key")
                        .0
                }
                Action::ToggleGear(item) => gear_key(item),
                Action::Pickup(id) => {
                    keys.push_str(&format!(",{id}"));
                    '.'
                }
                Action::ToggleInstance(id) => {
                    keys.push_str(&format!(";{id}"));
                    'e'
                }
                Action::Drop {
                    id,
                    count,
                    position,
                } => {
                    debug_assert_eq!(position, self.initial.world.player());
                    keys.push_str(&format!(";{id}*{count}"));
                    '.'
                }
                Action::DropCharges { .. }
                | Action::Sleep(_)
                | Action::Consume(_)
                | Action::ConsumeAnyway(_)
                | Action::TrySleep { .. }
                | Action::Shoot(_)
                | Action::Aim(_)
                | Action::AimedShot { .. }
                | Action::AimedShotAtResident { .. }
                | Action::Throw { .. }
                | Action::Hurl { .. }
                | Action::ReachAt { .. }
                | Action::ReachOffset { .. }
                | Action::EquipPickup(..)
                | Action::Wield(_)
                | Action::Wear(_)
                | Action::Pour { .. }
                | Action::InstallGunMod(_)
                | Action::InstallWithKit(..)
                | Action::RemoveGunMod(_)
                | Action::SetShieldSide(..)
                | Action::Charge { .. }
                | Action::Discharge { .. } => {
                    unreachable!("relay routes only collect and equip supplies")
                }
            };
            keys.push(key);
        }
        keys
    }

    /// The same order drives the sheet, its cursor, and the replayed choice.
    /// Every skill of the scenario world, in the groups of BN's screen, and
    /// the scenario. Reading the character data is slow, so do it once.
    pub(crate) fn character_notes(&self) -> &CharacterNotes {
        self.character_notes.get_or_init(|| {
            let Ok(catalog) = self.mission.world.map().catalog().character_catalog() else {
                return CharacterNotes::default();
            };
            let intro = self.mission.character().and_then(|profile| {
                let scenario = catalog.scenarios.get(&profile.scenario)?;
                Some(scenario.description.clone())
            });
            let mut skills: Vec<_> = catalog
                .skills
                .into_values()
                // BN has no row for the skill of whatever weapon is held.
                .filter(|skill| !skill.tags.contains("contextual_skill"))
                .map(|skill| {
                    let group = SKILL_GROUPS
                        .iter()
                        .position(|id| skill.display_category == *id)
                        .unwrap_or(SKILL_GROUPS.len());
                    (group, skill)
                })
                .collect();
            skills.sort_by(|(a, x), (b, y)| (a, &x.name, &x.id).cmp(&(b, &y.name, &y.id)));
            let skills = skills
                .into_iter()
                .map(|(group, skill)| SheetSkill {
                    id: skill.id,
                    group,
                    description: skill.description,
                })
                .collect();
            CharacterNotes { skills, intro }
        })
    }

    pub(crate) fn character_skills(&self) -> Vec<&str> {
        #[cfg(feature = "lua")]
        let world = &self.mission.world;
        #[cfg(feature = "lua")]
        if !world.lua_skills().is_empty() {
            return world.lua_skills().iter().map(String::as_str).collect();
        }
        if self.mission.scenario_world() {
            let ids = &self.character_notes().skills;
            if !ids.is_empty() {
                return ids.iter().map(|skill| skill.id.as_str()).collect();
            }
        }
        self.mission
            .training()
            .into_iter()
            .flat_map(|t| t.skills.keys().map(String::as_str))
            .collect()
    }

    pub fn character_last_offset(&self, page: usize) -> usize {
        match page {
            1 => self.character_skills().len(),
            2 if self.mission.scenario_world() => {
                let world = &self.mission.world;
                let traits = world.controlled_companion().map_or_else(
                    || self.mission.character().map_or(0, |p| p.traits.len()),
                    |body| body.traits.len(),
                );
                let perks = world.map().catalog().perk_catalog().ok();
                let visible = world
                    .perks()
                    .filter(|id| {
                        perks
                            .and_then(|catalog| catalog.get(id))
                            .is_some_and(|perk| !perk.hidden)
                    })
                    .count();
                traits + visible + usize::from(world.martial_style().is_some())
            }
            2 => self.mission.character().map_or(0, |p| p.traits.len()),
            // The overview scrolls until every screen has shown the last
            // cause, so the limit does not depend on the screen or language.
            _ => return self.mood_causes().len().saturating_sub(MOOD_LEAST_SHOWN),
        }
        .saturating_sub(1)
    }

    /// The reasons for the mood that the character page lists.
    pub(crate) fn mood_causes(&self) -> Vec<MoraleSource> {
        let mut causes = self
            .mission
            .training()
            .map_or_else(Vec::new, Training::morale_sources);
        causes.retain(|cause| cause.points != 0);
        causes
    }

    #[cfg(feature = "lua")]
    pub(crate) fn lua_skill_selection(&self) -> Option<&str> {
        if self.mode != Mode::Character || self.character_page != 1 {
            return None;
        }
        self.mission
            .world
            .lua_skills()
            .get(self.character_offset)
            .map(String::as_str)
    }
    pub(crate) fn can_upgrade_stat_slot(&self) -> bool {
        self.mode == Mode::Character
            && self.character_page == 0
            && self.mission.world.free_stat_points() > 0
            && (!self.mission.scenario_world()
                || (!self.mission.phase.finished() && self.mission.world.left_body().is_none()))
    }

    fn character_key(&mut self, key: char) -> Result<()> {
        match key {
            #[cfg(feature = "lua")]
            'y' | '.' if self.lua_skill_selection().is_some() => {
                ensure!(
                    !self.mission.scenario_world()
                        || (!self.mission.phase.finished()
                            && self.mission.world.left_body().is_none()),
                    "no survivor training here"
                );
                let id = self.lua_skill_selection().expect("selected").to_owned();
                self.mission.world.lua_raise_skill(&id)?;
                self.commands.truncate(self.committed);
                self.commands.push_str("%]");
                self.commands.push_str(&"j".repeat(self.character_offset));
                self.commands.push_str("y%");
                self.commit_setting();
            }
            '1'..='4' if self.can_upgrade_stat_slot() => {
                use crt_core::character::GrowableStat;
                let stat = match key {
                    '1' => GrowableStat::Strength,
                    '2' => GrowableStat::Dexterity,
                    '3' => GrowableStat::Intelligence,
                    _ => GrowableStat::Perception,
                };
                self.mission.world.upgrade_stat(stat)?;
                self.commands.truncate(self.committed);
                self.commands.push('%');
                self.commands.push(key);
                self.commands.push('%');
                self.commit_setting();
            }
            't' if self.character_page == 1 && self.mission.scenario_world() => {
                let id = self
                    .character_skills()
                    .get(self.character_offset)
                    .context("no selected skill")?
                    .to_string();
                self.mission.world.toggle_skill_training(&id)?;
                self.commands.truncate(self.committed);
                self.commands.push_str("%]");
                self.commands.push_str(&"j".repeat(self.character_offset));
                self.commands.push_str("t%");
                self.commit_setting();
            }
            '%' => self.cancel(),
            '[' | ']' => {
                self.character_page = (self.character_page + if key == ']' { 1 } else { 2 }) % 3;
                self.character_offset = 0;
            }
            'k' | 'w' => self.character_offset = self.character_offset.saturating_sub(1),
            'j' | 's' => {
                self.character_offset =
                    (self.character_offset + 1).min(self.character_last_offset(self.character_page))
            }
            _ => bail!("use [ or ] to change page, j or k to scroll, and % to close"),
        }
        Ok(())
    }

    pub fn editing(&self) -> bool {
        self.menu.editing
            || self.menu.letter.is_some()
            || self.crafting.editing
            || self.homestead.editing
            || self.vehicle.editing
            || self.mobility.pet_name.is_some()
            || self.community.trade_query().is_some()
            || self.text_field().is_some()
    }

    pub(crate) fn start_menu_visible(&self) -> bool {
        #[cfg(feature = "lua")]
        {
            self.mission.world.lua_start_menu().is_some()
        }
        #[cfg(not(feature = "lua"))]
        {
            false
        }
    }

    pub(crate) fn conversation_prompt(&self) -> bool {
        #[cfg(feature = "lua")]
        {
            self.mode == Mode::Community
                && self
                    .community
                    .lua
                    .as_ref()
                    .is_some_and(|m| m.question.is_some())
        }
        #[cfg(not(feature = "lua"))]
        {
            false
        }
    }

    pub fn key(&mut self, key: char) -> Result<()> {
        self.key_from(key, KeyOrigin::Player)
    }

    fn key_from(&mut self, key: char, origin: KeyOrigin) -> Result<()> {
        let hauls = self.mission.world.hauling() && self.asks_about_transfers();
        let look = hauls.then(|| rest::Look::new(&self.mission.world));
        let result = self.dispatch_key(key, origin);
        self.replay_stops_wait = false;
        result?;
        if let Some(look) = look {
            self.ask_about_haul(look, Default::default());
        }
        self.settle()?;
        Ok(())
    }

    /// Type a whole text into the open field. A full stop or slash can close
    /// a search; the rest is then dropped, because it would be commands. A
    /// text that does not fit leaves the field as it was.
    pub(crate) fn type_text(&mut self, text: &str) -> Result<()> {
        if self.community.trade_query().is_some() {
            return self.community.append_trade_query(text);
        }
        // Typing is free, so only the menu that holds the field changes.
        let before = (
            self.menu.clone(),
            self.crafting.clone(),
            self.homestead.clone(),
            self.vehicle.clone(),
            self.mobility.clone(),
            self.panel.clone(),
        );
        for ch in text.chars() {
            if !self.editing() {
                break;
            }
            if let Err(error) = self.key(ch) {
                (
                    self.menu,
                    self.crafting,
                    self.homestead,
                    self.vehicle,
                    self.mobility,
                    self.panel,
                ) = before;
                return Err(error);
            }
        }
        Ok(())
    }

    /// Finish an action. A choice can make the survivor pass out, and then
    /// this is true.
    fn settle(&mut self) -> Result<bool> {
        let slept = self.mission.world.resolve_effect_sleep()?;
        if slept {
            if self.mission.world.hp() == 0 {
                self.mission.phase = crate::mission::Phase::Dead;
            }
            self.cancel();
        }
        self.body_news()?;
        // A death in a list or a conversation passes no action of the world.
        self.mission.world.minirose_dead_mans_switch();
        self.follow_course();
        self.tell_theft();
        self.arrest_order()?;
        self.remember();
        self.leave_memorial();
        Ok(slept)
    }

    /// Whether the safe mode keeps a survivor of a scenario from walking.
    pub(crate) fn safe_mode_warns(&self) -> bool {
        self.mission.world.scenario_origin().is_some()
            && self.safe_mode.threat(&self.mission).is_some()
    }

    fn safe_mode_stops_step(&mut self) -> bool {
        let Some(message) = self.safe_mode.check_step(&self.mission) else {
            return false;
        };
        // A stopped step on a new or imported BN map has no recorded
        // action. Show the warning on the map and in the message log.
        if self.mission.scenario_world() || self.mission.imported_world() {
            self.observe_message(message);
        } else {
            self.tell(message);
            self.remember();
        }
        true
    }

    fn dispatch_key(&mut self, key: char, origin: KeyOrigin) -> Result<()> {
        self.notice = None;
        if self.stair_push.is_some() {
            return self.stair_push_key(key.to_ascii_lowercase());
        }
        if self.stair_one_way.is_some() {
            return self.stair_one_way_key(key.to_ascii_lowercase());
        }
        if self.mode == Mode::Mobility && self.mobility.pet_name.is_some() {
            return self.mobility_key(key);
        }
        if self.community.trade_query().is_some() {
            return self.community.trade_query_key(key);
        }
        if self.text_field().is_some() {
            return self.panel_key(key);
        }
        if self.theft.is_some() && !key.eq_ignore_ascii_case(&'r') {
            return self.theft_key(key.to_ascii_lowercase());
        }
        // BN tells `a` from `A`, so an item letter is read before the case goes.
        if self.menu.pickup.is_some() && self.mode == Mode::Nearby && self.theft.is_none() {
            return self.item_key(key);
        }
        if self.menu.letter.is_some() && self.mode.item_list() {
            return self.letter_key(key, origin);
        }
        if let Some(action) = self.panel().and_then(PanelMenu::npc_confirmation) {
            return self.npc_confirmation_key(action, key);
        }
        // S stops the attempt, while c and C differ on the next question.
        // Read the original letter before list navigation folds its case.
        if let Some(row) = self.sleep_shortcut(key) {
            return self.pick(sleep::PANEL.id, row, '.');
        }
        // Wait menu shortcuts are case-sensitive (`w` vs `W`) and take
        // precedence over cursor movement (`w`, `k`).
        if self.panel().is_some_and(|p| p.id == rest::WAIT.id) {
            if let Some(row) = self.panel_shortcut(key) {
                return self.pick(rest::WAIT.id, row.id, '.');
            }
            if key.is_ascii_uppercase() {
                bail!("no such action in this list");
            }
        }
        // K tracks the vehicle. Lowercase k still moves the selection up.
        if key == 'K' && self.panel().is_some_and(|p| p.id == vehicles::CONTROLS.id) {
            return self.panel_key(key);
        }
        if let Some(row) = self.examine_shortcut(key) {
            if !row.enabled {
                return Ok(());
            }
            return self.pick(look::EXAMINE.id, row.id, '.');
        }
        // Read uppercase dialogue keys before list navigation folds their case.
        if self.panel().is_some_and(|p| p.id == community::TALK.id)
            && self.mission.scenario_world()
            && self.paged_list()
        {
            if key == 'a' && self.panel.aside.is_some() {
                return self.pick(community::TALK.id, community::OKAY, '.');
            }
            if community::Aside::key(key).is_some() {
                // A selected danger reserves Y for its explicit confirmation.
                if key == 'Y' {
                    let list = crate::view::panels::current(self, Default::default())
                        .context("no open list")?;
                    if let Some(row) = list.rows.iter().find(|r| r.selected && r.danger) {
                        return self.pick(list.id, row.id, 'y');
                    }
                }
                return self.pick(community::TALK.id, 0, key);
            }
        }
        // Preserve exact bindings even when a raw key bypasses the browser.
        // T cannot tear a curtain, and A cannot add a creature rule.
        if key.is_ascii_uppercase()
            && self.panel().is_some_and(|menu| {
                menu.id == look::EXAMINE.id && menu.cursor.is_none()
                    || menu.id == look::LIST_ITEMS.id && key == 'A'
            })
        {
            bail!("no such action in this list");
        }
        let original = key;
        let key = key.to_ascii_lowercase();
        #[cfg(feature = "lua")]
        if key != 'r' && self.mission.world.lua_start_menu().is_some() {
            let n = key
                .to_digit(10)
                .context("choose a Lua menu number or 0 to cancel")? as i32;
            self.mission
                .world
                .lua_choose_start(if n == 0 { -1 } else { n })?;
            self.commands.truncate(self.committed);
            self.commands.push(key);
            self.commit_setting();
            return Ok(());
        }
        if self.mode == Mode::Panel && key != 'r' {
            return self.panel_key(key);
        }
        if self.autodrive_takes(key) {
            return self.autodrive_key(key);
        }
        if self.mode == Mode::Move && key != 'r' && self.mission.world.arrest_question().is_some() {
            return self.arrest_order();
        }
        if let Some(def) = panels::bound_to(key).filter(|_| self.mode == Mode::Move) {
            return self.open_panel(def.id);
        }
        if self.mode == Mode::Move && self.mission.world.animal_work().is_some() {
            ensure!(
                matches!(key, '_' | 'm' | 'r'),
                "continue or cancel animal work with _"
            );
        }
        if self.mode == Mode::Move && self.mission.world.pet_stash_activity().is_some() {
            ensure!(
                matches!(key, '_' | 'm' | 'r'),
                "resume or cancel the pending pet transfer with _"
            );
        }
        if self.mode == Mode::Vehicle && (key != 'r' || self.vehicle.editing) {
            return self.vehicle_key(key);
        }
        if self.mode == Mode::Move && key == '$' {
            return self.begin_vehicle();
        }
        // A rider walks: his keys are those of the map.
        let rider = self.mission.world.rider();
        // BN `ACTION_SMASH` (`s` -> `'X'`) pulls the handbrake while driving (#391).
        let drive_key = if original == 'X'
            && matches!(origin, KeyOrigin::Player)
            && !self.mission.world.passenger_only()
        {
            '5'
        } else {
            key
        };
        if self.mode == Mode::Move
            && !rider
            && self.mission.world.boarded_vehicle().is_some()
            && matches!(
                drive_key,
                'w' | 's' | 'a' | 'd' | '7' | '9' | '1' | '3' | '5' | '.'
            )
            // Whoever hangs in the air just waits there.
            && !(matches!(drive_key, '5' | '.') && self.mission.world.hovers())
        {
            return self.vehicle_key(drive_key);
        }
        // At the controls the stair keys change the altitude.
        if self.mode == Mode::Move
            && !rider
            && matches!(key, '[' | ']')
            && self.mission.world.flight_enabled()
            && self.mission.world.boarded_vehicle().is_some()
            && !self.mission.world.passenger_only()
        {
            return self.vehicle_key(if key == '[' { '>' } else { '<' });
        }
        if self
            .mission
            .world
            .boarded_vehicle()
            .is_some_and(|v| v.speed != 0)
        {
            // Inspection is free. Only driving and braking may advance the clock.
            ensure!(
                match self.mode {
                    Mode::Move => {
                        matches!(key, 'm' | 'i' | '%' | '?' | '#' | 'r')
                            || rider
                                && (matches!(key, '.' | '5' | 'o' | 'c')
                                    || direction_for_key(key).is_some())
                    }
                    Mode::Inventory => matches!(key, 'i' | 'r'),
                    _ => true,
                },
                "brake first"
            );
        }
        // BN distinguishes the map from missions and pickup from grab.
        // Keep these bindings out of prompts, item letters and older games.
        let scenario = self.mission.scenario_world();
        if !scenario
            && self.mode == Mode::Move
            && original == 'g'
            && self.mission.pickup_window()
            && matches!(origin, KeyOrigin::Player)
        {
            return self.scenario_action("pickup");
        }
        if !scenario
            && self.mode == Mode::Move
            && original == 'G'
            && self.mission.imported_world()
            && matches!(origin, KeyOrigin::Player)
        {
            if self.release_grab()? {
                return Ok(());
            }
            return self.begin_grab();
        }
        let key = match (scenario, self.mode, original) {
            (true, Mode::Open | Mode::Close, '.' | '5') => {
                self.door_here();
                return Ok(());
            }
            (true, Mode::Overmap, _) if self.overmap_search.is_some() => {
                anyhow::bail!("finish the map search first");
            }
            (true, Mode::Move | Mode::Overmap, 'M') => return self.begin_journal(),
            (true, Mode::Overmap, _) if !matches!(key, 'm' | 'r') => {
                return self.pan_overmap(original);
            }
            // The BN web keymap sends X for smash so direct WASD movement
            // and replayed southward steps keep their original meaning.
            (true, Mode::Move, 'X') => return self.open_panel(look::SMASH.id),
            (true, Mode::Move, 'G') => {
                if self.release_grab()? {
                    return Ok(());
                }
                return self.begin_grab();
            }
            // Manual scenarios use the same one-square selection as the
            // browser. Old g + id replays and comma keep physical ids.
            (true, Mode::Move, 'g')
                if self.mission.world.manual_pickup() && matches!(origin, KeyOrigin::Player) =>
            {
                return self.scenario_action("pickup");
            }
            // BN's `chat`. Older games and replays keep C for a door.
            (true, Mode::Move, 'C')
                if matches!(origin, KeyOrigin::Player) && (bn::chat::CHAT.available)(self) =>
            {
                return self.open_panel(bn::chat::CHAT.id);
            }
            (true, Mode::Move, 'g') => ',',
            (true, Mode::Move, '>') => '[',
            (true, Mode::Move, '<') => ']',
            _ => key,
        };
        if self.mode == Mode::Community && key != 'r' {
            return self.community_key(key);
        }
        if self.mode == Mode::Move && key == '"' {
            return self.begin_community();
        }
        if self.mode == Mode::Weather && key != 'r' {
            if key == '#' {
                self.cancel();
                return Ok(());
            }
            let scan = match key {
                'g' => crt_core::Scan::Ground,
                's' => crt_core::Scan::Body,
                'b' => crt_core::Scan::Implant,
                _ => bail!("close weather with #"),
            };
            ensure!(!self.mission.phase.finished(), "campaign has ended");
            self.mission.world.scan_radiation(scan)?;
            self.mission.last = None;
            self.mission.clear_work_reports();
            self.legacy_pickup = None;
            self.commands.truncate(self.committed);
            self.commands.extend(['#', key, '#']);
            self.commit_commands();
            if self.mission.world.hp() == 0 {
                self.mission.phase = crate::mission::Phase::Dead;
                self.cancel();
            }
            return Ok(());
        }
        if self.mode == Mode::Move && key == '#' && self.mission.world.weather().is_some() {
            self.mode = Mode::Weather;
            return Ok(());
        }
        if self.mode == Mode::Powers && key != 'r' {
            // The BN implant controls have different meanings in lowercase.
            let setting =
                self.powers.page == PowersPage::Implants && matches!(original, 'S' | 'H' | 'A');
            return self.powers_key(if setting { original } else { key });
        }
        if self.mode == Mode::Move && key == '0' {
            return self.begin_powers();
        }
        if self.mode == Mode::Tactics && key != 'r' {
            return self.tactics_key(key);
        }
        if self.mode == Mode::Move && key == '@' {
            return self.begin_tactics();
        }
        // Uppercase `E` opens the active Effects tab shown in the HUD prompt,
        // keeping lowercase `e` for the legacy valley bat shortcut.
        if original == 'E'
            && self.mode == Mode::Move
            && self.mission.campaign.is_some()
            && self.mission.world.monster_tactics_enabled()
            && self.mission.world.boarded_vehicle().is_none()
            && !self.mission.phase.finished()
            && self
                .mission
                .world
                .native_modifiers()
                .any(|e| !crate::view::effects::is_hidden(e.id))
        {
            return self.begin_tactics_page(tactics::TacticsPage::Effects);
        }
        if self.mode == Mode::Mobility && key != 'r' {
            return self.mobility_key(key);
        }
        if self.mode == Mode::Move && key == '_' {
            return self.begin_mobility();
        }
        if self.mode == Mode::Homestead && (key != 'r' || self.homestead.editing) {
            return self.homestead_key(key);
        }
        if self.mode == Mode::Move && key == '|' {
            return self.begin_homestead();
        }
        if self.mode == Mode::Crafting && (key != 'r' || self.crafting.editing) {
            // Preserve uppercase while typing (e.g. `Q:` vs `q:`) and for `U`.
            let menu = &self.crafting;
            let key = if menu.browsing() && (menu.editing || original == 'U') {
                original
            } else {
                key
            };
            return self.craft_key(key);
        }
        if self.mode == Mode::Move && key == '+' {
            return self.begin_craft();
        }
        if self.mode.item_list()
            && (key != 'r' || self.menu.editing || self.item_action().is_some())
        {
            return self.item_key_from(original, origin);
        }
        if self.mode == Mode::Aim && key != 'r' {
            return self.aim_key(key);
        }
        if self.mode == Mode::Character && key != 'r' {
            return self.character_key(key);
        }
        if self.mode == Mode::Move && key == '%' && self.mission.character().is_some() {
            self.mode = Mode::Character;
            return Ok(());
        }
        if self.mode == Mode::Rest && key != 'r' {
            return self.rest_key(key, origin);
        }
        if self.mission.campaign.is_some() && self.mode == Mode::Move {
            if key == '^' && self.mission.world.senses_enabled() && !self.mission.world.has_lamp() {
                return self.switch_light();
            }
            if self.mission.world.senses_enabled() && matches!(key, '^' | '&') {
                self.act(
                    key,
                    if key == '^' {
                        Action::ToggleLight
                    } else {
                        Action::Shout
                    },
                );
                return Ok(());
            }
            if key == '~' {
                self.begin_rest();
                return Ok(());
            }
            if matches!(key, '[' | ']') && self.mission.levels_enabled() {
                return self.vertical_step(key);
            }
            if key == '>' {
                return self.approach_exit();
            }
            // A scenario checks safe mode before a boundary crossing or a
            // pause too. Earlier campaigns only checked ordinary steps.
            if scenario
                && (matches!(key, '.' | '5') || direction_for_key(key).is_some())
                && self.safe_mode_stops_step()
            {
                return Ok(());
            }
            if let Some(dir) = direction_for_key(key) {
                if !self.mission.phase.finished()
                    && !rider
                    && !self.mission.world.shifts_furniture(dir)
                    && self.mission.region_exit(dir) == Some(self.mission.world.player())
                {
                    return self.cross_boundary(dir);
                }
            }
        }
        if self.mode == Mode::Move && matches!(key, '>' | '<') && self.mission.sector_id().is_some()
        {
            return self.travel(key);
        }
        if self.mode == Mode::Move && self.mission.world.ranged_enabled() {
            match key {
                '*' if scenario && matches!(origin, KeyOrigin::Player) => return self.fire(),
                '*' => return self.begin_aim(None),
                ':' | '-' => {
                    self.act(
                        key,
                        if key == ':' {
                            Action::Reload
                        } else {
                            Action::Unload
                        },
                    );
                    return Ok(());
                }
                _ => {}
            }
        }
        if self.mode == Mode::Combat && key != 'r' {
            return self.combat_key(key);
        }
        if self.mode == Mode::Move && key == '?' && self.mission.world.combat_enabled() {
            // The final exchange is still useful after death or transmission.
            self.mode = Mode::Combat;
            return Ok(());
        }
        if self.mode == Mode::Treat && key != 'r' {
            if key == 'f' {
                self.cancel();
            } else if key == 'd' && self.mission.world.disinfectant_count() > 0 {
                self.treat_disinfect = !self.treat_disinfect;
            } else {
                let (_, part) = treatment_choices()
                    .find(|&(binding, _)| binding == key)
                    .context("choose a body part with 1-6 or cancel with f")?;
                if self.treat_disinfect {
                    if let Some((id, slot, kind, _)) = self.mission.world.disinfectant_choice() {
                        self.apply_carried_remedy(id, slot, kind, Some((key, part)))?;
                    } else {
                        self.treat_disinfect = false;
                        self.act(key, Action::Treat(part));
                    }
                } else {
                    self.act(key, Action::Treat(part));
                }
            }
            return Ok(());
        }
        if matches!(self.mode, Mode::Move | Mode::Inventory) && matches!(key, ',' | ';') {
            self.mode = if key == ',' {
                Mode::Nearby
            } else {
                Mode::Carried
            };
            return Ok(());
        }
        if self.mode == Mode::Overmap
            && !scenario
            && key == 'g'
            && self.mission.stair_guide_enabled()
        {
            self.next_exit();
            return Ok(());
        }
        if self.mode == Mode::Overmap && !matches!(key, 'm' | 'r') {
            bail!("close the overmap with m first");
        }
        if self.mode == Mode::Reach && key != 'r' {
            let direction = direction_for_key(key).context("expected a direction after /")?;
            self.act(key, Action::Reach(direction));
            return Ok(());
        }
        if self.mission.survival {
            let extra_gear = (key == '=')
                .then(|| {
                    let world = &self.mission.world;
                    self.mission.extra_item().filter(|&item| {
                        world.weapon_stats(item).is_some()
                            || (world.combat_enabled() && world.armor_stats(item).is_some())
                    })
                })
                .flatten();
            let gear = if key == '=' {
                extra_gear.filter(|&item| self.mission.world.count(item) > 0)
            } else {
                gear_for_key(key)
            };
            let player = matches!(origin, KeyOrigin::Player);
            if let Some(item) = gear {
                if player && self.ask_before_shortcut(item) {
                    return Ok(());
                }
                self.act(key, Action::ToggleGear(item));
                return Ok(());
            }
            if key == '=' {
                let target = {
                    let world = &self.mission.world;
                    world
                        .weapon_instance()
                        .filter(|&id| {
                            world
                                .instance(id)
                                .is_some_and(|it| world.grip_stats(it.kind).is_some())
                        })
                        .or_else(|| {
                            world
                                .instances()
                                .find(|it| {
                                    it.position.is_none()
                                        && !it.equipped
                                        && world.weapon_stats(it.kind).is_some()
                                        && world.gear_change(it.id) != Outcome::Blocked
                                })
                                .map(|it| it.id)
                        })
                };
                if let Some(id) = target {
                    if player && self.ask_before_gear(id) {
                        return Ok(());
                    }
                    #[cfg(feature = "lua")]
                    if self
                        .mission
                        .world
                        .lua_item_question(Action::ToggleInstance(id))?
                        .is_some()
                    {
                        self.mode = Mode::Carried;
                        self.menu.id = Some(id);
                        self.menu.callback_key = Some('e');
                        return Ok(());
                    }
                    self.act('e', Action::ToggleInstance(id));
                    return Ok(());
                }
                if let Some(item) = extra_gear {
                    self.act(key, Action::ToggleGear(item));
                    return Ok(());
                }
            }
        }
        if self.mode == Mode::Inventory && !matches!(key, 'i' | 'f' | 'r') {
            bail!("close the inventory with i first");
        }
        let direction = match key {
            'i' => {
                self.mode = if self.mode == Mode::Inventory {
                    Mode::Move
                } else {
                    Mode::Inventory
                };
                return Ok(());
            }
            'f' if self.mission.survival => {
                if self.mission.world.injuries().is_some() {
                    ensure!(
                        matches!(self.mode, Mode::Move | Mode::Inventory),
                        "choose a direction first"
                    );
                    if !self.mission.phase.finished() {
                        self.mode = Mode::Treat;
                    }
                } else {
                    self.act(key, Action::Bandage);
                }
                return Ok(());
            }
            '!' if self.mission.survival && self.mode == Mode::Move => {
                self.act(key, Action::ToggleRun);
                return Ok(());
            }
            'm' if (scenario || self.mission.valley.is_some())
                && (self.mode == Mode::Overmap
                    || self.mission.phase != crate::mission::Phase::Dead) =>
            {
                self.map_travel.put_away();
                // The survivor walked there by hand in the meantime.
                if self.map_travel.path.last() == Some(&self.overmap_player()) {
                    self.map_travel.clear();
                }
                self.mode = if self.mode == Mode::Overmap {
                    Mode::Move
                } else {
                    // A door prompt can also open the map. Start both views
                    // together so a previous private selection stays private.
                    if scenario {
                        self.overmap_search = None;
                        self.public_overmap_center = None;
                        self.overmap_cursor = self.overmap_surface.then(|| {
                            let [x, y] = self.mission.world.atlas_position();
                            [x, y, 0]
                        });
                        self.overmap_fast = false;
                    }
                    Mode::Overmap
                };
                return Ok(());
            }
            'g' if self.mission.valley.is_some() => {
                if self.mission.campaign.is_some() {
                    self.next_exit();
                } else {
                    self.guide = !self.guide;
                    let (ko, en) = if self.guide {
                        ("목표 경로 안내: 켬", "Objective guide: ON")
                    } else {
                        ("목표 경로 안내: 끔", "Objective guide: OFF")
                    };
                    self.notice = Some(Notice::Kept(crate::messages::Message::new(
                        crate::view::marks::Tone::Good,
                        ko,
                        en,
                    )));
                }
                self.mode = Mode::Move;
                return Ok(());
            }
            'o' | 'c'
                if scenario && self.mode == Mode::Move && matches!(origin, KeyOrigin::Player) =>
            {
                return self.scenario_door(key == 'o', false);
            }
            'o' => {
                self.mode = Mode::Open;
                return Ok(());
            }
            'c' => {
                self.mode = Mode::Close;
                return Ok(());
            }
            '/' if self.mission.survival => {
                if self.mission.world.reaches_squares() {
                    self.begin_reach()?;
                } else if !self.mission.phase.finished() {
                    self.mode = Mode::Reach;
                }
                return Ok(());
            }
            'r' => {
                self.mission = self.initial.clone();
                self.observe_scenario_edges();
                self.resume_clock(None);
                self.guide = false;
                self.guide_exit = None;
                self.guide_stair = None;
                if let Ok(mut cache) = self.guide_cache.lock() {
                    cache.clear();
                }
                self.cancel();
                self.legacy_pickup = None;
                self.commands.clear();
                self.committed = 0;
                self.haul_ended = 0;
                self.report = None;
                self.announced = None;
                self.history = Default::default();
                self.safe_mode = crate::safe_mode::SafeMode::at_start(&self.mission);
                self.tell_tumbled();
                self.scenario_controls = Default::default();
                if let Some(course) = &mut self.course {
                    course.again();
                }
                self.follow_course();
                return Ok(());
            }
            '.' | '5' => {
                self.act(key, Action::Wait);
                return Ok(());
            }
            _ => direction_for_key(key).with_context(|| format!("unknown key {key:?}"))?,
        };
        let action = match self.mode {
            Mode::Move => {
                if !scenario && self.safe_mode_stops_step() {
                    return Ok(());
                }
                if self.mission.world.mech_would_push(direction) {
                    self.mech_push(key, direction);
                    return Ok(());
                }
                Action::Step(direction)
            }
            Mode::Open => Action::Open(direction),
            Mode::Close => Action::Close(direction),
            Mode::Overmap
            | Mode::Rest
            | Mode::Character
            | Mode::Weather
            | Mode::Community
            | Mode::Mobility
            | Mode::Vehicle
            | Mode::Powers
            | Mode::Tactics
            | Mode::Homestead
            | Mode::Crafting
            | Mode::Inventory
            | Mode::Reach
            | Mode::Treat
            | Mode::Combat
            | Mode::Aim
            | Mode::Nearby
            | Mode::Carried
            | Mode::Panel => {
                unreachable!("modal input handled above")
            }
        };
        self.act(key, action);
        Ok(())
    }

    pub fn replay(&mut self, keys: &str) -> Result<()> {
        // A nearby enemy used to end the attempt. A recorded answer right
        // after a bedtime choice or numbered sleep distinguishes new games.
        let unanswered = |rest: std::iter::Enumerate<std::str::Chars<'_>>| {
            let mut next = rest
                .map(|(_, key)| key)
                .skip_while(|key| key.is_whitespace());
            !"{interrupted:".chars().all(|key| next.next() == Some(key))
        };
        let mut characters = keys.chars().enumerate();
        while let Some((i, key)) = characters.next() {
            // The list that asks about sleep opens by itself. A recorded
            // command after it was chosen without it.
            self.leave_sleep_question();
            self.leave_interrupt_question();
            self.replay_stops_wait = self.mode == Mode::Rest
                && matches!(key, '1'..='8')
                && !answer_follows(characters.clone());
            // Closing the test results costs no moves and is absent from the replay.
            if self.mode == Mode::Panel && self.panel.id == powers::blood::PANEL.id {
                self.cancel();
            }
            if key == '*'
                && self.mode == Mode::Move
                && matches!(self.mission.last, Some((Outcome::Dropped(_), _)))
                && characters
                    .clone()
                    .next()
                    .is_some_and(|(_, next)| next == ';')
            {
                // Aiming begins with a star too, but no list opens after it.
                self.together = true;
            } else if key == '!' && self.mode == Mode::Aim {
                let (_, trigger) = characters
                    .next()
                    .context("expected an aimed shot after !")?;
                self.confirmed_aimed_shot(trigger)
                    .with_context(|| format!("replay character {}", i + 1))?;
            } else if key == 'z'
                && self.mode == Mode::Mobility
                && !self.mobility.submenu()
                && self.mission.world.native_pet_orders_enabled()
            {
                self.replay_pet_name(&mut characters)
                    .with_context(|| format!("replay character {}", i + 1))?;
            } else if key == '{' && !self.editing() {
                let mut record = String::from(key);
                while !record.ends_with('}') && record.len() <= panels::record::RECORD_LIMIT {
                    let Some((_, next)) = characters.next() else {
                        break;
                    };
                    record.push(next);
                }
                self.replay_stops_wait =
                    record.starts_with("{interrupted:") && !answer_follows(characters.clone());
                self.notice = None;
                self.replay_stops_sleep = (record.starts_with("{sleep:")
                    || record.starts_with("{sleep-question:"))
                    && unanswered(characters.clone());
                let result = self.replay_record(&record);
                self.replay_stops_sleep = false;
                result.with_context(|| format!("replay character {}", i + 1))?;
            } else if !key.is_whitespace()
                || ((self.editing() || self.mobility.stash.is_some()) && key == ' ')
                || (self.text_field().is_some() && key == '\n')
            {
                self.replay_stops_sleep =
                    self.mode == Mode::Rest && self.sleeping && unanswered(characters.clone());
                let result = self.key_from(key, KeyOrigin::Replay);
                self.replay_stops_sleep = false;
                result.with_context(|| format!("replay character {}", i + 1))?;
            }
            // A ringing alarm used to end the wait without a question.
            if self
                .scenario_controls
                .interrupted
                .as_ref()
                .is_some_and(|q| q.kind == interrupt::Distraction::Alert)
                && !answer_follows(characters.clone())
            {
                self.scenario_controls.interrupted = None;
            }
        }
        ensure!(
            keys.is_empty() || !matches!(self.mode, Mode::Open | Mode::Close | Mode::Reach),
            "expected a direction after o, c or /"
        );
        Ok(())
    }
}

/// BN's refusal in `avatar_action::move` to displace a friend. Over a border
/// the refusal of `game::place_player` is here too, because no step begins.
fn friend_warning(world: &World<'_>, action: Action) -> Option<Message> {
    let Action::Step(dir) = action else {
        return None;
    };
    let (friend, fixed) = world
        .fixed_friend(dir)
        .map(|m| (m, true))
        .or_else(|| world.edge_friend_in_the_way(dir))?;
    let [ko, en] = crate::view::names::said_languages().map(|l| {
        crate::view::news::called(
            l.creature_name(world, friend),
            world.pet_display_name(friend),
        )
    });
    Some(if fixed {
        Message::new(
            Tone::Warn,
            &format!("{ko}(을)를 옮길 수 없습니다."),
            &format!("You can't displace your {en}."),
        )
    } else {
        crate::view::news::immovable(&ko, &en)
    })
}

/// Why a rider cannot take that step.
fn seat_warning(world: &World<'_>, action: Action) -> Option<Message> {
    let Action::Step(direction) = action else {
        return None;
    };
    let (ko, en) = match world.seat_refusal(direction)? {
        SeatRefusal::Moving => (
            "달리는 차량에서 내릴 수 없습니다.",
            "You cannot leave a moving vehicle.",
        ),
        SeatRefusal::InTheAir => (
            "공중에 떠 있는 차량에서 내릴 수 없습니다.",
            "You cannot leave a vehicle in the air.",
        ),
        SeatRefusal::EngineOn
            if world
                .boarded_vehicle()
                .is_some_and(|v| world.vehicle_is_pedal_only(v.id)) =>
        {
            (
                "페달을 멈추기 전에는 내릴 수 없습니다.",
                "Stop pedaling before you leave.",
            )
        }
        SeatRefusal::EngineOn => (
            "시동을 끄기 전에는 내릴 수 없습니다.",
            "Stop the engine before you leave.",
        ),
        SeatRefusal::OtherVehicle => (
            "다른 차량이 길을 막고 있습니다.",
            "There is another vehicle in the way.",
        ),
        SeatRefusal::Unsafe => (
            "차량의 그 칸은 지금 위험합니다.",
            "That part of the vehicle is currently unsafe.",
        ),
        SeatRefusal::Wall => (
            "차량 벽을 통과할 수 없습니다.",
            "You can't walk through that vehicle's wall.",
        ),
        SeatRefusal::Occupied => (
            "동료와 자리를 바꿀 수 없습니다.",
            "You cannot swap places here.",
        ),
    };
    Some(Message::new(Tone::Warn, ko, en))
}

/// Why a vehicle door did not move. Games without vehicle doors never get a
/// reason, so their checkpoints do not change.
fn door_warning(world: &World<'_>, action: Action) -> Option<Message> {
    let here = world.player();
    let (at, open) = match action {
        Action::Open(direction) => (here.neighbor(direction)?, true),
        Action::OpenHere => (here, true),
        Action::Close(direction) => (here.neighbor(direction)?, false),
        _ => return None,
    };
    let (ko, en) = match world.door_refusal(here, at, open)? {
        DoorRefusal::Occupied(_) => ("누가 서 있어 닫을 수 없습니다.", "Someone is in the way."),
        DoorRefusal::InsideOnly if open => (
            "차 안에서만 열 수 있습니다.",
            "It only opens from the inside.",
        ),
        DoorRefusal::InsideOnly => (
            "차 안에서만 닫을 수 있습니다.",
            "It only closes from the inside.",
        ),
        DoorRefusal::AlreadyOpen => ("이미 열려 있습니다.", "It is already open."),
        DoorRefusal::AlreadyClosed => ("이미 닫혀 있습니다.", "It is already closed."),
        DoorRefusal::Nothing => ("여닫을 문이 없습니다.", "There is no door here."),
        DoorRefusal::Riding => (
            "이 탈것에 탄 채로는 문을 다룰 수 없습니다.",
            "You can't use doors on this mount.",
        ),
        DoorRefusal::Locked => ("문이 잠겨 있습니다.", "The door is locked."),
    };
    Some(Message::new(Tone::Warn, ko, en))
}

/// A following answer distinguishes old, automatically stopped waits from
/// waits where the player chose what to do after the interruption.
fn answer_follows(keys: impl Iterator<Item = (usize, char)>) -> bool {
    let mut next = keys
        .map(|(_, key)| key)
        .skip_while(|key| key.is_whitespace());
    "{interrupted:".chars().all(|key| next.next() == Some(key))
}
