//! Everything a client needs to draw the game for its player. It is a pure
//! function of its arguments, owns its data and holds no file path. Build it
//! once per change of the session or the desk, not once per picture.
use crt_core::{
    overmap::{Landscape, Overmap, RegionCoord, RegionKind, Site, REGION_SIZE},
    vehicles::AutopilotMode,
    BodyPart, Direction, EdgeCreature, EdgeSubject, Season, Side, ThermalPart, MOVES_PER_TURN,
    PLAYER_MAX_HP,
};
use serde::Serialize;

pub(crate) use super::actions::ActionItem;
pub(crate) use super::crafting::browser::RecipeSheet;
pub(crate) use super::homestead::browser::ConstructionSheet;
pub(crate) use super::items::browser::InventorySheet;
use super::{
    flames::on_fire,
    marks::Tone,
    panels::{self, ListPanel},
    question::{self, Prompt},
    scene::{Flashes, Scene},
    screen::{map_mode, plain, scrollable_with, Screen},
    sheet_notes::{self, Note},
    sight::Seen,
    tutorial, Language, View,
};
use crate::{
    client::{
        sounds::{heard_for, Heard},
        status::Status,
    },
    controls::{Mode, Notice, Session},
    mission::{Phase, SIDES},
};

/// The graphical and web clients share a fixed text screen.
pub(super) const SCREEN_ROWS: u16 = 34;

/// Maximum number of recent colored log entries embedded in `Snapshot`.
/// Full history (255 entries) remains accessible through the `\` messages panel.
const MAX_SNAPSHOT_MESSAGES: usize = 40;
/// Maximum number of visible nearby creatures embedded in `Snapshot.nearby`.
const MAX_SNAPSHOT_NEARBY: usize = 12;

#[derive(Clone, Debug, PartialEq, Serialize)]
pub(crate) struct Snapshot {
    pub language: Language,
    pub mode: Mode,
    /// Rises with every recorded action and never goes down. An event with a
    /// new number is played once. Nothing is played for the first snapshot.
    pub action: u64,
    /// Covers everything below, which stays as it was. Any command that is
    /// not one of its answers cancels it and does nothing else, except for
    /// save, load, slot and quit.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub question: Option<Prompt>,
    /// The goals of the tutorial beside the game.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub goals: Option<tutorial::GoalPanel>,
    /// The route, the save slots and the last refusal of this front end.
    pub status: Status,
    /// Draw the scene. Otherwise the screen replaces it.
    pub map: bool,
    pub editing: bool,
    /// The active BN item selector, absent for legacy lists and follow-up prompts.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub item_action: Option<&'static str>,
    /// The player can compose or paste a trade search without sending keys.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub trade_edit: Option<panels::EditView>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub trade: Option<Box<super::community::TradeSheet>>,
    pub scrollable: bool,
    /// The text of 84 columns and 34 rows, without the map. The web map
    /// can wrap a longer warning in its footer.
    pub screen: Screen,
    pub scene: Scene,
    /// While a player browses another floor, spectators keep the physical map.
    #[serde(skip)]
    pub spectator_scene: Option<Box<Scene>>,
    pub hud: Hud,
    pub actions: Vec<ActionItem>,
    /// BN action IDs for the player's Enter menu. The browser supplies the
    /// current bindings and localized labels from the corresponding submenu.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub suggested_actions: Vec<&'static str>,
    /// Paging, cursor, filter and confirmation of the open screen.
    pub navigation: Vec<ActionItem>,
    /// The open list as data. The rows of the screen are made from it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub list: Option<ListPanel>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub flames: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub healing: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub blast_toll: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub trap: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub vehicle: Option<String>,
    /// Active grab warning surfaced directly to top HUD warnings.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub grabbed: Option<String>,
    /// Active injury/pain/bleed/bite/infection summary for top HUD warnings.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub injuries_alert: Option<String>,
    /// Ranged aiming telemetry when `mode == Mode::Aim`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub aim: Option<AimInfo>,
    /// Active overmap exit / survival guidance description.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub guide: Option<String>,
    /// BN `visuals` screen distortion is active.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub visuals: bool,
    /// Compact mini-overmap grid centered on the player (mapped/known tiles only).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub overmap_mini: Option<OvermapMini>,
    /// A private overlay kept out of the shared screen and sidebar.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub map_notes: Option<Box<crate::map_notes::NoteSheet>>,
    /// Sprites of the large map. Spectators keep the letters.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub chart_tiles: Option<Box<super::chart::ChartTiles>>,
    /// What BN's look window says about the square under the cursor.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub look_sheet: Option<Box<super::look::sheet::LookSheet>>,
    /// The mission window of a scenario survivor.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub journal: Option<Box<super::community::JournalSheet>>,
    /// Seconds from the start of the game, to age the messages.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub log_now: Option<u64>,
    /// The bionics or the mutations window of a scenario survivor.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub powers: Option<Box<super::power_sheet::PowerSheet>>,
    /// Spectators see neither the marked sidebar nor the private cursor
    /// used to browse notes and search results.
    #[serde(skip)]
    pub public_chart: Option<Box<PublicChart>>,
    /// Strictly visible nearby monsters and NPCs, sorted by distance.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub nearby: Vec<NearbyEntity>,
    /// Recent colored message log entries, oldest-first, capped at `MAX_SNAPSHOT_MESSAGES`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub messages: Vec<LogEntry>,
    /// Full BN 6-box character sheet, populated only when `mode == Mode::Character`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub character_sheet: Option<Box<CharacterSheet>>,
    /// The browser can lay out an inventory without parsing terminal columns.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub inventory: Option<Box<InventorySheet>>,
    /// Only the player receives the interactive construction browser.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub construction: Option<Box<ConstructionSheet>>,
    /// Only present while browsing recipes in a scenario.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub recipes: Option<Box<RecipeSheet>>,
    /// Sound cues heard during `action`. A front end plays them only when
    /// `action` is strictly greater than the last action it played.
    pub heard: Heard,
}

/// Preserve the numeric format for safe JavaScript integers. Larger seeds
/// need decimal text so a browser can display and reuse the exact world.
fn serialize_seed<S: serde::Serializer>(
    seed: &Option<u64>,
    serializer: S,
) -> Result<S::Ok, S::Error> {
    match seed {
        Some(value) if *value >= 1_u64 << 53 => serializer.collect_str(value),
        _ => seed.serialize(serializer),
    }
}

/// The survivor's own condition and the state of the game as numbers. It
/// holds nothing that the text screens do not show.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub(crate) struct Hud {
    /// The player-facing name and profession of a named survivor.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub survivor: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub clock: Option<Clock>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub approx_clock: Option<ApproxClock>,
    /// Remaining seconds in timed survival/relay mode when no calendar clock exists.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub countdown_seconds: Option<u32>,
    #[serde(
        skip_serializing_if = "Option::is_none",
        serialize_with = "serialize_seed"
    )]
    pub seed: Option<u64>,
    pub health: Gauge,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub vitals_only: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub worst_limb: Option<LimbGauge>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub stamina: Option<Gauge>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub power: Option<Gauge>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mana: Option<Gauge>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub oxygen: Option<String>,
    pub pace: Pace,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub needs: Option<Needs>,
    pub finished: bool,
    /// Traps can be found and inspected in this game.
    pub traps: bool,
    /// The notice line reports the last action. It then goes before the
    /// event line.
    pub reported: bool,
    /// The two lines under the map: what happened, and the last action.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub event: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
    /// All six `BodyPart::MAIN` health pools and wound/thermal flags when injuries are enabled.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub limbs: Vec<LimbDetail>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stats: Option<StatBlock>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub morale: Option<i16>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub focus: Option<u16>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub effective_focus: Option<u16>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pain: Option<u16>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub speed_penalty: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub safe_mode: Option<SafeModeHud>,
    /// Current tile sound level (`None` when deaf).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sound: Option<i32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub deaf: Option<bool>,
    /// How well the survivor sees fine work: 1 (bright) to 5 (very dark).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub light: Option<u8>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scent: Option<u8>,
    /// BN `movecounter`: what the last action was charged, not the next step.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub move_cost: Option<u32>,
    /// BN shows the speed and the movement mode of the survivor also on board.
    pub speed: u32,
    pub gait: Gait,
    /// The words of the status line that other rows of the sidebar repeat.
    pub status_words: Vec<&'static str>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub wielded: Option<WieldedInfo>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub martial_style: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub martial_technique: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub martial_buffs: Option<usize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub needs_status: Option<NeedsStatus>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub env: Option<EnvInfo>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub place: Option<PlaceInfo>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub carry: Option<CarryHud>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub vehicle_hud: Option<VehicleHud>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub(crate) struct CarryHud {
    pub weight_mg: u64,
    pub capacity_mg: u64,
    pub volume_ml: u64,
    pub storage_ml: u64,
}

impl From<crt_core::Load> for CarryHud {
    fn from(load: crt_core::Load) -> Self {
        Self {
            weight_mg: load.weight_mg,
            capacity_mg: load.capacity_mg,
            volume_ml: load.volume_ml,
            storage_ml: load.storage_ml,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub(crate) struct CharacterSheet {
    pub can_train: bool,
    pub page: usize,
    pub offset: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub skill_prompt: Option<SkillPrompt>,
    pub name: String,
    pub profession: String,
    pub scenario: String,
    pub location: String,
    pub sex: String,
    pub age: u8,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub height_cm: Option<u8>,
    pub total_xp: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stat_points: Option<i32>,
    pub stats: StatBlock,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub encumbrance: Vec<EncumbPart>,
    pub speed: SpeedSheet,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub traits: Vec<String>,
    /// Foregrounds in the same order as the translated traits and their notes.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub trait_colors: Vec<u8>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub perks: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub bionics: Vec<BionicRow>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub effects: Vec<EffectRow>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub skills: Vec<SkillRow>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub morale_causes: Vec<MoraleCauseRow>,
    /// Descriptions for the rows of the lists with the same names.
    pub notes: SheetNotes,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub(crate) struct SheetNotes {
    pub stats: Vec<Note>,
    pub encumbrance: Vec<Note>,
    pub traits: Vec<String>,
    pub bionics: Vec<String>,
    pub skills: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub(crate) struct EncumbPart {
    pub label: String,
    pub encumb: u32,
    /// How much of it comes from garments on the same layer.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub layers: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub warmth_label: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub warmth_tone: Option<Tone>,
    /// BN's number for the temperature of the part.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub warmth: Option<i16>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub(crate) struct SpeedSheet {
    pub move_cost: u32,
    pub current_speed: u32,
    pub pain: u16,
    pub morale: i16,
    pub focus: u16,
    pub effective_focus: u16,
    pub speed_penalty: u32,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub(crate) struct BionicRow {
    pub name: String,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub active: bool,
    pub count: u16,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub(crate) struct EffectRow {
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub part: Option<String>,
    pub intensity: i32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub duration: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub(crate) struct SkillPrompt {
    pub lines: Vec<String>,
    pub question: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub(crate) struct SkillRow {
    /// The heading above the skills of the same kind.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub group: Option<&'static str>,
    pub training: bool,
    pub name: String,
    pub level: u8,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rating: Option<String>,
    pub practice: u32,
    pub required: u32,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub(crate) struct MoraleCauseRow {
    pub label: String,
    pub points: i32,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub(crate) struct LimbGauge {
    pub label: String,
    pub value: u32,
    pub max: u32,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub(crate) struct LimbThermal {
    pub label: String,
    pub level: u8,
    pub tone: Tone,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub(crate) struct LimbDetail {
    pub id: &'static str,
    pub label: String,
    pub hp: u16,
    pub max_hp: u16,
    #[serde(default, skip_serializing_if = "is_zero_u16")]
    pub bleeding: u16,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub fractured: bool,
    /// The bar of a broken limb is blue with a splint and grey without.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub splinted: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub bitten: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub infected: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub bandaged: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub disinfected: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thermal: Option<LimbThermal>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub(crate) struct StatBlock {
    pub strength: u8,
    pub dexterity: u8,
    pub intelligence: u8,
    pub perception: u8,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub strength_base: Option<u8>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dexterity_base: Option<u8>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub intelligence_base: Option<u8>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub perception_base: Option<u8>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub(crate) struct SafeModeHud {
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub enabled: bool,
    #[serde(default, skip_serializing_if = "is_zero_usize")]
    pub ignored: usize,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub(crate) struct WieldedInfo {
    pub name: String,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub ranged: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ammo: Option<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub dry: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fire_mode: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub condition_damage: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub condition_max: Option<u32>,
}

/// One word of BN's needs panel. An empty text means that BN prints nothing.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub(crate) struct NeedLabel {
    pub text: &'static str,
    pub color: &'static str,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub(crate) struct NeedsStatus {
    pub hunger: NeedLabel,
    pub thirst: NeedLabel,
    pub fatigue: NeedLabel,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ill_label: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub drunk_label: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub heat: Option<NeedLabel>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub wetness: Option<u8>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub wetness_label: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub(crate) struct EnvInfo {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub year: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub season: Option<Season>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub day: Option<u8>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub time_of_day: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub moon: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub weather: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub weather_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub temp_c: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub humidity: Option<u8>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub wind_kmh: Option<u16>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub wind_degrees: Option<u16>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub precipitation: Option<u8>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub acidic: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub sheltered: bool,
    pub elevation: i8,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub light_level: Option<f32>,
    #[serde(default, skip_serializing_if = "is_true")]
    pub has_watch: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub(crate) struct PlaceInfo {
    pub label: String,
    pub zone: String,
    pub x: i32,
    pub y: i32,
    pub z: i8,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub(crate) struct VehicleHud {
    pub name: String,
    /// The place of the fuel needle from 0 (empty) to 4 (full), and its color.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fuel: Option<(u8, &'static str)>,
    pub facing: Direction,
    pub speed: i8,
    pub engine_on: bool,
    pub lights_on: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub locked: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub alarm: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub passenger: bool,
    pub charge: u64,
    pub capacity: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub speed_limit: Option<i8>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cruise: Option<i8>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub autopilot: Option<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub remote: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub solar_w: Option<i32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub wind_w: Option<i32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub water_w: Option<i32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reactor_w: Option<i32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub flight: Option<FlightHud>,
}

/// The instruments of an aircraft. Speeds in km/h.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub(crate) struct FlightHud {
    pub altitude: i8,
    pub flying: bool,
    /// Lift in percent of the weight, now and of the balloons alone.
    pub lift: u32,
    pub idle: u32,
    pub takeoff: u32,
    pub safe: u32,
    pub top: u32,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct OvermapTile {
    pub x: u8,
    pub y: u8,
    pub glyph: char,
    pub tone: Tone,
    pub fg: Option<u8>,
    pub bg: Option<u8>,
    pub label: Option<String>,
    pub here: bool,
    pub target: bool,
    pub mapped: bool,
}

impl Serialize for OvermapTile {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        use serde::ser::SerializeStruct;
        let mut st = serializer.serialize_struct("OvermapTile", 10)?;
        st.serialize_field("x", &self.x)?;
        st.serialize_field("y", &self.y)?;
        if !is_space(&self.glyph) {
            st.serialize_field("glyph", &self.glyph)?;
        }
        if self.mapped || self.here || self.target || self.tone != Tone::Muted {
            st.serialize_field("tone", &self.tone)?;
        }
        if let Some(fg) = self.fg {
            st.serialize_field("fg", &fg)?;
        }
        if let Some(bg) = self.bg {
            st.serialize_field("bg", &bg)?;
        }
        if let Some(label) = &self.label {
            st.serialize_field("label", label)?;
        }
        if self.here {
            st.serialize_field("here", &self.here)?;
        }
        if self.target {
            st.serialize_field("target", &self.target)?;
        }
        if !self.mapped {
            st.serialize_field("mapped", &self.mapped)?;
        }
        st.end()
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub(crate) struct OvermapMini {
    pub kind: &'static str,
    pub width: u8,
    pub height: u8,
    pub tiles: Vec<OvermapTile>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub(crate) struct NearbyEntity {
    pub kind: &'static str,
    pub name: String,
    pub glyph: char,
    pub tone: Tone,
    pub attitude: &'static str,
    pub dx: i32,
    pub dy: i32,
    pub dist: u16,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hp: Option<u16>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_hp: Option<u16>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub burning: bool,
    /// Color of the name in BN's compass: how dangerous the kind is.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub danger: Option<&'static str>,
    /// It sees the survivor: BN's mark for `hostile`, `neutral` or `friendly`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub watches: Option<&'static str>,
    /// This resident follows the survivor.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub follower: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub(crate) struct LogEntry {
    pub id: u64,
    /// Seconds from the start of the game, for the age in BN's log window.
    pub at: u64,
    pub count: u32,
    pub tone: Tone,
    #[serde(skip_serializing_if = "Age::is_new")]
    pub age: Age,
    pub text: String,
}

/// `game_message::get_color`: a line is bright when it comes, dim for five
/// turns and dark gray after that.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Age {
    New,
    Recent,
    Old,
}

impl Age {
    fn is_new(&self) -> bool {
        *self == Self::New
    }

    /// All in moves of the world. The last action began at `began`.
    fn of(at: u64, began: u64, now: u64) -> Self {
        if at > began || at == now {
            Self::New
        } else if at + 5 * u64::from(MOVES_PER_TURN) >= now {
            Self::Recent
        } else {
            Self::Old
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub(crate) struct AimInfo {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub weapon: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ammo: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fire_mode: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub recoil: Option<u32>,
    pub distance: u16,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_range: Option<u16>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub target_name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub target_hp: Option<u16>,
    pub blocked: bool,
    pub hint: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub(crate) struct Clock {
    pub year: u64,
    pub season: crt_core::Season,
    pub day: u8,
    pub hour: u8,
    pub minute: u8,
    pub second: u8,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub(crate) struct ApproxClock {
    pub year: u64,
    pub season: crt_core::Season,
    pub day: u8,
    pub label: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub(crate) struct Gauge {
    pub value: u32,
    pub max: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(tag = "by", rename_all = "snake_case")]
pub(crate) enum Pace {
    Walking {
        speed: u32,
    },
    Running {
        speed: u32,
    },
    /// On board without the wheel. `walks` is set in campaigns that let one
    /// walk around, and `speed` while such a vehicle rolls.
    Passenger {
        #[serde(skip_serializing_if = "std::ops::Not::not")]
        walks: bool,
        #[serde(skip_serializing_if = "is_still")]
        speed: i8,
    },
    /// Speed in squares per action, negative in reverse, and charge in kJ.
    Driving {
        heading: Direction,
        speed: i8,
        engine: bool,
        charge: u64,
    },
}

/// `Character::get_movement_mode`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Gait {
    Walk,
    Run,
    Crouch,
    Prone,
}

impl Gait {
    fn of(world: &crt_core::World<'_>) -> Self {
        match world.posture() {
            _ if world.is_running() => Self::Run,
            crt_core::Posture::Crouching => Self::Crouch,
            crt_core::Posture::Prone => Self::Prone,
            crt_core::Posture::Standing => Self::Walk,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub(crate) struct Needs {
    pub hunger: i32,
    pub thirst: i32,
    pub fatigue: i32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub healthy_kcal: Option<i32>,
}

fn is_still(speed: &i8) -> bool {
    *speed == 0
}

fn is_true(value: &bool) -> bool {
    *value
}

fn is_zero_u16(value: &u16) -> bool {
    *value == 0
}

fn is_zero_usize(value: &usize) -> bool {
    *value == 0
}

fn is_space(value: &char) -> bool {
    *value == ' '
}

/// BN's spell panel also opens for a depleted pool or a mana-powered
/// spell. A display override alone never gives the survivor a reserve.
pub(super) fn sidebar_mana(world: &crt_core::World<'_>) -> Option<Gauge> {
    let value = world.mana();
    let max = world.max_mana();
    let show = world.map().catalog().options().bool("ALWAYS_SHOW_MANA") == Some(true)
        || value < max
        || world
            .known_spells()
            .any(|(spell, _)| spell.source == crt_core::SpellEnergy::Mana);
    show.then_some(Gauge { value, max })
}

impl Hud {
    fn new(game: &Session, screen: &Screen, view: &View, language: Language) -> Self {
        let mission = &game.mission;
        let world = &mission.world;
        let here = world.player();
        let pace = if world.passenger_only() {
            Pace::Passenger {
                walks: world.rider(),
                speed: world
                    .boarded_vehicle()
                    .filter(|_| world.rider())
                    .map_or(0, |v| v.speed),
            }
        } else if let Some(v) = world.boarded_vehicle() {
            Pace::Driving {
                heading: v.facing,
                speed: v.speed,
                engine: world.lead_deck(v).engine_on,
                charge: world.vehicle_charge(v.id),
            }
        } else if world.is_running() {
            Pace::Running {
                speed: world.speed(),
            }
        } else {
            Pace::Walking {
                speed: world.speed(),
            }
        };
        let line = |index: usize| {
            let row = screen.body.get(index).filter(|_| map_mode(game))?;
            Some(plain(&row.line))
        };
        let exact = world.shows_exact_time();
        let now = mission.clock();
        let countdown_seconds = if now.is_none()
            && (mission.in_sector() || mission.survival)
            && !mission.phase.finished()
        {
            u32::try_from(mission.remaining() / u64::from(crt_core::MOVES_PER_TURN)).ok()
        } else {
            None
        };
        let injuries = world.injuries();
        let worst_limb = injuries.and_then(|inj| {
            inj.parts()
                .filter(|(_, st)| st.hp < st.max_hp && st.max_hp > 0)
                .min_by_key(|(_, st)| (u64::from(st.hp) * 100 / u64::from(st.max_hp.max(1)), st.hp))
                .map(|(part, st)| LimbGauge {
                    label: language.body_part(part).to_owned(),
                    value: st.hp.into(),
                    max: st.max_hp.into(),
                })
        });
        let limbs = build_limbs(world, language);
        let stats = build_stats(game);
        let training = mission.training();
        let morale = training.map(crt_core::character::Training::effective_morale);
        let focus = training.map(|t| t.focus);
        let effective_focus = training.map(crt_core::character::Training::effective_focus);
        let pain = injuries.map(crt_core::Injuries::pain);
        let needs_opt = world.needs();
        let exposure_opt = world.exposure();
        let speed_penalty = (injuries.is_some() || needs_opt.is_some() || exposure_opt.is_some())
            .then(|| {
                injuries.map_or(0, crt_core::Injuries::speed_penalty)
                    + needs_opt.map_or(0, crt_core::Needs::speed_penalty)
                    + exposure_opt.map_or(0, crt_core::Exposure::speed_penalty)
            })
            .filter(|&p| p > 0);
        let safe_mode = world
            .in_wave(crt_core::gates::UI_SAFE_MODE)
            .then_some(SafeModeHud {
                enabled: game.safe_mode.enabled,
                ignored: game.safe_mode.ignored.len(),
            });
        let (sound, deaf, light, scent) = if world.senses_enabled() {
            let is_deaf = world.is_deaf();
            (
                (!is_deaf).then(|| sound_shown(game)),
                is_deaf.then_some(true),
                Some(world.light_step()),
                Some(world.scent_at(here)),
            )
        } else {
            (None, None, None, None)
        };
        let move_cost = Some(game.moves_spent());
        let wielded = build_wielded(game, view);
        let catalog = world.map().catalog();
        let martial_style = world
            .martial_style()
            .map(|s| language.style_name(catalog, &s.id).to_owned());
        let martial_technique = world
            .active_technique()
            .map(|t| language.technique_name(catalog, &t.id).to_owned());
        let buff_count = world.martial_buffs().len();
        let martial_buffs = (buff_count > 0).then_some(buff_count);
        let needs_status = build_needs_status(world, language);
        let env = build_env_info(game, now, exact, language);
        let place = Some(build_place_info(game, view, language));
        let carry = Some(world.load().into());
        let vehicle_hud = build_vehicle_hud(world, language);
        let power = (world.bionic_capacity_j() > 0).then(|| Gauge {
            value: u32::try_from(world.bionic_power_j()).unwrap_or(u32::MAX),
            max: u32::try_from(world.bionic_capacity_j()).unwrap_or(u32::MAX),
        });
        let mana = sidebar_mana(world);
        Self {
            survivor: if let Some(body) = world.controlled_companion() {
                let name = language.resident_name(world, &body.name);
                let role = language.text("동료", "Companion");
                Some(format!("{name} · {role}"))
            } else {
                mission.survivor_name().and_then(|name| {
                    let profile = mission.character()?;
                    let job = language.profession_title(&profile.title, profile.female);
                    Some(format!("{name} · {job}"))
                })
            },
            clock: now.filter(|_| exact).map(|now| Clock {
                year: now.year,
                season: now.season,
                day: now.day,
                hour: now.hour,
                minute: now.minute,
                second: now.second,
            }),
            approx_clock: now.filter(|_| !exact).map(|now| ApproxClock {
                year: now.year,
                season: now.season,
                day: now.day,
                label: crt_core::World::approx_time_label(now, language.korean()).to_owned(),
            }),
            countdown_seconds,
            seed: mission.seed(),
            health: Gauge {
                value: world.hp().into(),
                max: PLAYER_MAX_HP.into(),
            },
            vitals_only: injuries.is_some(),
            worst_limb,
            stamina: world.survivor().map(|survivor| Gauge {
                value: survivor.stamina,
                max: world.stamina_max(),
            }),
            power,
            mana,
            oxygen: world.oxygen().map(|air| format!("O₂ {air}s")),
            pace,
            needs: needs_opt.map(|n| Needs {
                hunger: n.hunger,
                thirst: n.thirst,
                fatigue: n.fatigue,
                healthy_kcal: Some(n.healthy_kcal),
            }),
            finished: mission.phase.finished(),
            traps: world.traps_enabled(),
            reported: game.notice.is_some(),
            event: line(0),
            message: line(1),
            limbs,
            stats,
            morale,
            focus,
            effective_focus,
            pain,
            speed_penalty,
            safe_mode,
            sound,
            deaf,
            light,
            scent,
            move_cost,
            speed: world.speed(),
            gait: Gait::of(world),
            status_words: view.status_words(game),
            wielded,
            martial_style,
            martial_technique,
            martial_buffs,
            needs_status,
            env,
            place,
            carry,
            vehicle_hud,
        }
    }
}

fn limb_id(part: BodyPart) -> &'static str {
    match part {
        BodyPart::Head => "head",
        BodyPart::Torso => "torso",
        BodyPart::ArmL => "arm_l",
        BodyPart::ArmR => "arm_r",
        BodyPart::LegL => "leg_l",
        BodyPart::LegR => "leg_r",
        _ => "torso",
    }
}

fn thermal_part_for(part: BodyPart) -> ThermalPart {
    match part {
        BodyPart::Head => ThermalPart::Head,
        BodyPart::ArmL => ThermalPart::ArmL,
        BodyPart::ArmR => ThermalPart::ArmR,
        BodyPart::LegL => ThermalPart::LegL,
        BodyPart::LegR => ThermalPart::LegR,
        _ => ThermalPart::Torso,
    }
}

fn thermal_status(t: crt_core::BodyTemperature, language: Language) -> Option<LimbThermal> {
    if t.recovering {
        return Some(LimbThermal {
            label: language.text("동상 회복", "Rewarming").to_owned(),
            level: 1,
            tone: Tone::Warn,
        });
    }
    match t.frostbite() {
        2 => {
            return Some(LimbThermal {
                label: language.text("동상", "Frostbite").to_owned(),
                level: 3,
                tone: Tone::Danger,
            });
        }
        1 => {
            return Some(LimbThermal {
                label: language.text("약한 동상", "Frostnip").to_owned(),
                level: 2,
                tone: Tone::Warn,
            });
        }
        _ => {}
    }
    let cold = t.cold();
    let hot = t.hot();
    if cold > 0 && cold >= hot {
        let (ko, en, tone) = match cold {
            3 => ("심한 추위", "Freezing", Tone::Danger),
            2 => ("매우 추움", "Very cold", Tone::Danger),
            _ => ("차가움", "Chilly", Tone::Warn),
        };
        return Some(LimbThermal {
            label: language.text(ko, en).to_owned(),
            level: cold,
            tone,
        });
    }
    if hot > 0 {
        let (ko, en, tone) = match hot {
            3 => ("뜨거움", "Scorching", Tone::Danger),
            2 => ("매우 더움", "Very hot", Tone::Danger),
            _ => ("더움", "Hot", Tone::Warn),
        };
        return Some(LimbThermal {
            label: language.text(ko, en).to_owned(),
            level: hot,
            tone,
        });
    }
    None
}

fn build_limbs(world: &crt_core::World<'_>, language: Language) -> Vec<LimbDetail> {
    let Some(inj) = world.injuries() else {
        return Vec::new();
    };
    let thermal_parts = world.exposure().and_then(|e| e.parts.as_ref());
    inj.parts()
        .map(|(part, st)| {
            let thermal = thermal_parts.and_then(|parts| {
                let idx = thermal_part_for(part) as usize;
                parts
                    .get(idx)
                    .copied()
                    .and_then(|entry| thermal_status(entry, language))
            });
            LimbDetail {
                id: limb_id(part),
                label: language.body_part(part).to_owned(),
                hp: st.hp,
                max_hp: st.max_hp,
                bleeding: st.bleeding,
                fractured: st.fractured,
                splinted: st.fractured && world.splinted(part),
                bitten: st.bitten,
                infected: st.infected,
                bandaged: st.bandaged,
                disinfected: st.disinfected_seconds > 0,
                thermal,
            }
        })
        .collect()
}

fn build_stats(game: &Session) -> Option<StatBlock> {
    let profile = game.mission.character()?;
    let controlled = game.mission.world.controlled_companion();
    let stats = match &controlled {
        Some(body) => body.stats,
        None => game
            .mission
            .world
            .effective_attributes()
            .unwrap_or(profile.stats),
    };
    let base = controlled
        .is_none()
        .then(|| game.mission.world.base_attributes(profile.stats));
    Some(StatBlock {
        strength: stats.strength,
        dexterity: stats.dexterity,
        intelligence: stats.intelligence,
        perception: stats.perception,
        strength_base: base.map(|b| b.strength).filter(|&v| v != stats.strength),
        dexterity_base: base.map(|b| b.dexterity).filter(|&v| v != stats.dexterity),
        intelligence_base: base
            .map(|b| b.intelligence)
            .filter(|&v| v != stats.intelligence),
        perception_base: base
            .map(|b| b.perception)
            .filter(|&v| v != stats.perception),
    })
}

fn build_wielded(game: &Session, view: &View) -> Option<WieldedInfo> {
    let world = &game.mission.world;
    let weapon_id = world.weapon_instance();
    let cond = weapon_id.and_then(|id| world.weapon_condition(id));
    if world.ranged_enabled() {
        if let Some(gun) = world.wielded_ranged() {
            let firing_id = world.firing_weapon_id();
            let cond = firing_id.and_then(|id| world.weapon_condition(id));
            let selected = firing_id.and_then(|id| world.selected_auxiliary(id));
            let (part, kind, ammo, dry) = match selected {
                Some(ref aux) => (
                    Some(aux.mod_id),
                    aux.kind,
                    format!("{}/{}", aux.rounds, aux.capacity),
                    aux.rounds == 0,
                ),
                None => (
                    firing_id,
                    gun.weapon,
                    view.ammo_text(world, &gun, true),
                    gun.ammo.is_none(),
                ),
            };
            let fire_mode = if selected.is_some() {
                None
            } else {
                world.wielded_fire_mode().map(|m| {
                    if m == "DEFAULT" {
                        m
                    } else {
                        fire_mode_label(view.language, m)
                    }
                    .to_owned()
                })
            };
            return Some(WieldedInfo {
                name: view.name_of(&game.mission, part, kind).to_string(),
                ranged: true,
                ammo: Some(ammo),
                dry,
                fire_mode,
                condition_damage: cond.map(|c| c.damage),
                condition_max: cond.map(|c| c.max_damage),
            });
        }
    }
    let kind = world.weapon()?;
    Some(WieldedInfo {
        name: view.name_of(&game.mission, weapon_id, kind).to_string(),
        ranged: false,
        ammo: None,
        dry: false,
        fire_mode: None,
        condition_damage: cond.map(|c| c.damage),
        condition_max: cond.map(|c| c.max_damage),
    })
}

/// A healthy survivor's body holds food for a week.
const RESERVE_DAYS: f32 = 7.;

/// Character::get_hunger_description compares days of food left with the
/// days that a full reserve lasts.
fn hunger_status(n: &crt_core::Needs, language: Language) -> NeedLabel {
    let daily = n.healthy_kcal as f32 / RESERVE_DAYS;
    let left = if daily > 0. {
        (n.stored_kcal as f32 + n.stomach_kcal as f32) / daily
    } else {
        RESERVE_DAYS
    };
    let missing = RESERVE_DAYS - left;
    let (ko, en, color) = if missing <= 0. {
        ("배가 빵빵", "Engorged", "pink")
    } else if missing < 0.5 {
        ("포식함", "Sated", "green")
    } else if missing < 1. {
        ("배고픔", "Hungry", "yellow")
    } else if left * 2. > RESERVE_DAYS {
        ("매우 배고픔", "Very Hungry", "yellow")
    } else if left > 1. {
        ("심하게 굶음", "Famished", "light_red")
    } else {
        ("기아상태", "Starving", "red")
    };
    NeedLabel {
        text: language.text(ko, en),
        color,
    }
}

/// Character::get_thirst_description.
fn thirst_status(thirst: i32, language: Language) -> NeedLabel {
    let (ko, en, color) = match thirst {
        601.. => ("말라 죽기 직전", "Parched", "light_red"),
        481..=600 => ("탈수증", "Dehydrated", "light_red"),
        241..=480 => ("심한 갈증", "Very Thirsty", "yellow"),
        121..=240 => ("목마름", "Thirsty", "yellow"),
        61..=120 => ("", "", "white"),
        1..=60 => ("수분있음", "Hydrated", "green"),
        _ => ("물에 불음", "Turgid", "green"),
    };
    NeedLabel {
        text: language.text(ko, en),
        color,
    }
}

/// Character::get_fatigue_description.
fn fatigue_status(fatigue: i32, language: Language) -> NeedLabel {
    let (ko, en, color) = match fatigue {
        576.. => ("탈진함", "Exhausted", "red"),
        384..=575 => ("매우 피곤함", "Dead Tired", "light_red"),
        192..=383 => ("피곤함", "Tired", "yellow"),
        _ => ("", "", "white"),
    };
    NeedLabel {
        text: language.text(ko, en),
        color,
    }
}

/// temp_stat in src/panels.cpp names the body part that is furthest from a
/// comfortable temperature.
fn heat_status(exp: &crt_core::Exposure, language: Language) -> NeedLabel {
    let (hot, cold) = match &exp.parts {
        Some(parts) => (
            parts.iter().map(|p| p.hot()).max().unwrap_or_default(),
            parts.iter().map(|p| p.cold()).max().unwrap_or_default(),
        ),
        None => match exp.body_temp_centi_c {
            4300.. => (3, 0),
            4000..=4299 => (1, 0),
            3101..=3400 => (0, 1),
            ..=3100 => (0, 3),
            _ => (0, 0),
        },
    };
    let (ko, en, color) = match (hot, cold) {
        (3.., _) => ("불타는 중!", "Scorching!", "red"),
        (2, 0..=2) => ("뜨거움!", "Very hot!", "light_red"),
        (1, 0..=1) => ("따뜻함", "Warm", "yellow"),
        (0, 0) => ("평범함", "Comfortable", "green"),
        (_, 1) => ("차가움", "Chilly", "light_blue"),
        (_, 2) => ("매우 추움!", "Very cold!", "cyan"),
        _ => ("얼어붙음!", "Freezing!", "blue"),
    };
    NeedLabel {
        text: language.text(ko, en),
        color,
    }
}

fn build_needs_status(world: &crt_core::World<'_>, language: Language) -> Option<NeedsStatus> {
    let n = world.needs()?;
    let hunger = hunger_status(n, language);
    let thirst = thirst_status(n.thirst, language);
    let fatigue = fatigue_status(n.fatigue, language);
    let ill_label = match (n.sickness_seconds > 0, n.parasites) {
        (true, true) => Some(language.text("식중독·기생충", "Sick + parasites")),
        (true, false) => Some(language.text("식중독", "Food poisoning")),
        (false, true) => Some(language.text("기생충", "Parasites")),
        (false, false) if n.infestation.is_some_and(|p| p.nausea_seconds > 0) => {
            Some(language.text("메스꺼움", "Nausea"))
        }
        (false, false) if n.infestation.is_some_and(|p| p.blind_seconds > 0) => {
            Some(language.text("일시적 눈멂", "Temporarily blind"))
        }
        (false, false) if n.disease.is_some_and(|d| d.recover_seconds > 0) => {
            Some(language.text("회복 중", "Recovering"))
        }
        (false, false) => None,
    }
    .map(str::to_owned);
    let drunk_label = world
        .native_modifiers()
        .find(|m| m.id == "drunk" && m.intensity > 0)
        .map(|m| super::effects::name(language, m.id, m.intensity).to_owned());
    let (heat, wetness, wetness_label) = match world.exposure() {
        Some(exp) => {
            let heat = heat_status(exp, language);
            let wet_lbl = match exp.wetness {
                0 => language.text("보송", "Dry"),
                1..=24 => language.text("축축", "Damp"),
                25..=59 => language.text("젖음", "Wet"),
                60..=89 => language.text("흠뻑", "Soaked"),
                _ => language.text("물기 가득", "Drenched"),
            };
            (
                Some(heat),
                (exp.wetness > 0).then_some(exp.wetness),
                Some(wet_lbl.to_owned()),
            )
        }
        None => (None, None, None),
    };
    Some(NeedsStatus {
        hunger,
        thirst,
        fatigue,
        ill_label,
        drunk_label,
        heat,
        wetness,
        wetness_label,
    })
}

fn moon_label(language: Language, phase: u8) -> &'static str {
    match phase {
        0 => language.text("합삭", "New moon"),
        1 => language.text("초승달", "Waxing crescent"),
        2 => language.text("상현달", "First quarter"),
        3 => language.text("차오르는 달", "Waxing gibbous"),
        4 => language.text("보름달", "Full moon"),
        5 => language.text("기우는 달", "Waning gibbous"),
        6 => language.text("하현달", "Last quarter"),
        7 => language.text("그믐달", "Waning crescent"),
        _ => language.text("달", "Moon"),
    }
}

fn weather_label(language: Language, id: &str) -> &str {
    match id {
        "clear" => language.text("맑음", "Fair"),
        "sunny" => language.text("쨍쨍함", "Sunny"),
        "cloudy" => language.text("흐림", "Cloudy"),
        "light_drizzle" => language.text("이슬비", "Light Drizzle"),
        "drizzle" => language.text("가랑비", "Drizzle"),
        "rain" => language.text("비", "Rain"),
        "heavy_rain" => language.text("폭우", "Heavy Rain"),
        "thunder" => language.text("천둥치는 폭풍", "Thunder Storm"),
        "lightning" => language.text("번개치는 폭풍", "Lightning Storm"),
        "acid_drizzle" => language.text("산성 이슬비", "Acidic Drizzle"),
        "acid_rain" => language.text("산성비", "Acid Rain"),
        "light_flurries" => language.text("가벼운 눈", "Light Snowfall"),
        "flurries" => language.text("가랑눈", "Flurries"),
        "snowing" => language.text("눈", "Snowing"),
        "snowstorm" => language.text("눈보라", "Snowstorm"),
        _ => id,
    }
}

fn build_env_info(
    game: &Session,
    now: Option<crt_core::ClockReading>,
    exact: bool,
    language: Language,
) -> Option<EnvInfo> {
    let world = &game.mission.world;
    let w = world.weather();
    if now.is_none() && w.is_none() {
        return None;
    }
    let temp_c = w
        .filter(|_| world.shows_temperature())
        .map(|weather| world.local_temperature_c().unwrap_or(weather.temperature_c))
        .filter(|v| v.is_finite())
        .map(|v| (v * 10.0).round() / 10.0);
    Some(EnvInfo {
        year: now.map(|c| c.year),
        season: now.map(|c| c.season),
        day: now.map(|c| c.day),
        time_of_day: now.map(|c| language.daylight(c).to_owned()),
        moon: now.map(|c| moon_label(language, c.moon_phase).to_owned()),
        weather: w.map(|weather| weather_label(language, &weather.id).to_owned()),
        weather_id: w.map(|weather| weather.id.clone()),
        temp_c,
        humidity: w.map(|weather| weather.humidity),
        wind_kmh: w.map(|weather| weather.wind_kmh),
        wind_degrees: w.map(|weather| weather.wind_degrees),
        precipitation: w.map(|weather| weather.precipitation),
        acidic: w.is_some_and(|weather| weather.acidic),
        sheltered: world.sheltered(world.player()),
        elevation: world.elevation(),
        light_level: now
            .map(|c| c.light)
            .filter(|v| v.is_finite())
            .map(|v| (v * 100.0).round() / 100.0),
        has_watch: exact,
    })
}

fn valley_landscape_label(landscape: Landscape, language: Language) -> &'static str {
    match landscape {
        Landscape::Woods => language.text("숲", "Woods"),
        Landscape::Meadow => language.text("초지", "Meadow"),
        Landscape::River => language.text("강변", "River"),
        Landscape::Bridge => language.text("다리", "Bridge"),
        Landscape::Building(Site::Shelter) => language.text("대피소", "Shelter"),
        Landscape::Building(Site::Depot) => language.text("창고", "Depot"),
        Landscape::Building(Site::Tower) => language.text("중계탑", "Radio tower"),
        Landscape::Building(Site::Cabin) => language.text("오두막", "Cabin"),
    }
}

fn build_place_info(game: &Session, view: &View, language: Language) -> PlaceInfo {
    let mission = &game.mission;
    let world = &mission.world;
    let here = world.player();
    let zone = world.active_zone().to_owned();
    if mission.scenario_world() {
        let [x, y] = world.atlas_position();
        return PlaceInfo {
            label: language
                .scenario_name(mission, [x, y, i32::from(world.elevation())])
                .to_owned(),
            zone,
            x,
            y,
            z: world.elevation(),
        };
    }
    let label = if mission.campaign.is_some() {
        view.region_title(mission)
    } else if let Some(valley) = &mission.valley {
        let sector = Overmap::sector_of(here);
        let name = valley
            .region
            .sector(sector)
            .map_or("?", |s| valley_landscape_label(s.landscape, language));
        let addr = format!("{}{}", char::from(b'A' + sector.x as u8), sector.y + 1);
        format!("{addr} {name}")
    } else {
        zone.clone()
    };
    PlaceInfo {
        label,
        zone,
        x: i32::from(here.x),
        y: i32::from(here.y),
        z: world.elevation(),
    }
}

fn build_vehicle_hud(world: &crt_core::World<'_>, language: Language) -> Option<VehicleHud> {
    let v = world.boarded_vehicle()?;
    let lead = world.lead_deck(v);
    let sources = world.vehicle_power_sources(v.id);
    let to_i32 = |val: Option<u64>| val.map(|w| i32::try_from(w).unwrap_or(i32::MAX));
    let autopilot = if world.cruise_enabled() {
        match world.vehicle_autopilot_mode(v.id) {
            AutopilotMode::Follow => Some("follow".to_owned()),
            AutopilotMode::Patrol => Some("patrol".to_owned()),
            AutopilotMode::Off => None,
        }
    } else {
        None
    };
    // `vehicle::print_fuel_indicator`, with the colors of the fuel items.
    let fuel = world.vehicle_gauge(v.id).map(|(fuel, left, room)| {
        let color = match fuel.as_str() {
            "gasoline" | "avgas" => "light_red",
            "diesel" | "biodiesel" | "jp8" | "plut_cell" => "green",
            "battery" | "lamp_oil" => "yellow",
            "water" => "light_blue",
            "water_clean" => "light_cyan",
            "charcoal" | "coal_lump" => "dark_gray",
            _ => "light_gray",
        };
        (((left.min(room) * 99 / room) / 20) as u8, color)
    });
    Some(VehicleHud {
        fuel,
        name: language.vehicle_name(world, v).into_owned(),
        facing: v.facing,
        speed: v.speed,
        engine_on: lead.engine_on,
        lights_on: world.vehicle_shines(v.id),
        locked: lead.locked(),
        alarm: lead.alarm(),
        passenger: world.passenger_only(),
        charge: world.vehicle_charge(v.id),
        capacity: world.vehicle_capacity(v.id).unwrap_or_default(),
        speed_limit: world
            .vehicle_hazards_enabled()
            .then(|| world.vehicle_speed_limit(v.id))
            .flatten(),
        cruise: world
            .cruise_enabled()
            .then(|| world.vehicle_cruise(v.id))
            .flatten(),
        autopilot,
        remote: world.cruise_enabled() && world.vehicle_remote_controlled(v.id),
        solar_w: to_i32(sources.and_then(|s| s.solar)),
        wind_w: to_i32(sources.and_then(|s| s.wind)),
        water_w: to_i32(sources.and_then(|s| s.water_wheel)),
        reactor_w: to_i32(sources.and_then(|s| s.reactor)),
        flight: world.flight_report(v.id).map(|craft| {
            let share = |lift: u32| {
                (u64::from(lift) * 100 / u64::from(craft.weight.max(1))).min(9999) as u32
            };
            let kmh = |cmps: u32| (u64::from(cmps) * 36 / 1000) as u32;
            FlightHud {
                altitude: craft.altitude,
                flying: craft.flying,
                lift: share(craft.lift),
                idle: share(craft.idle_lift),
                takeoff: (f64::from(craft.takeoff) * 4.0 * 1.609) as u32,
                safe: kmh(craft.safe_speed),
                top: kmh(craft.max_speed),
            }
        }),
    })
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct PublicChart {
    pub screen: Option<Screen>,
    pub mini: Option<OvermapMini>,
}

/// Project an off-screen target onto the edge without looking up any terrain.
/// The offset between two valid overmap coordinates may exceed i32.
fn mini_waypoint([x, y, z]: [i32; 3], [tx, ty, tz]: [i32; 3], center: u8) -> (u8, u8, char) {
    let dx = i64::from(tx) - i64::from(x);
    let dy = i64::from(ty) - i64::from(y);
    let radius = i64::from(center);
    let distance = dx.abs().max(dy.abs()).max(radius);
    let project = |offset: i64| {
        let rounded = (offset.abs() * radius + distance / 2) / distance;
        (radius + offset.signum() * rounded) as u8
    };
    let glyph = match tz.cmp(&z) {
        std::cmp::Ordering::Equal => '*',
        std::cmp::Ordering::Greater => '^',
        std::cmp::Ordering::Less => 'v',
    };
    (project(dx), project(dy), glyph)
}

/// The number behind "Sound" in the sidebar, as the options window chooses it.
pub(super) fn sound_shown(game: &Session) -> i32 {
    let world = &game.mission.world;
    if game.mission.asks_at_pickup() && world.in_wave(crt_core::gates::UI_WORLD_OPTIONS) {
        let level = world.sound_level(game.action_start());
        game.scenario_controls.sound_display.value(level)
    } else {
        world.sound_at(world.player()).into()
    }
}

fn build_overmap_mini(
    game: &Session,
    language: Language,
    notes: &crate::map_notes::MapNotes,
    waypoint: Option<[i32; 3]>,
) -> Option<OvermapMini> {
    let mission = &game.mission;
    let world = &mission.world;
    let player = world.player();
    if mission.scenario_world() {
        let atlas =
            super::campaign::ScenarioAtlas::new(mission).with_mission_markers(waypoint.is_none());
        const SIDE: u8 = 9;
        const CENTER: u8 = SIDE / 2;
        let origin @ [px, py, pz] = game.overmap_player();
        // Only the exact player tile is redundant. On another floor the
        // center cell still needs to tell the player to go up or down.
        let waypoint = waypoint
            .filter(|&at| at != origin)
            .map(|at| mini_waypoint(origin, at, CENTER));
        let mut tiles = Vec::with_capacity(usize::from(SIDE).pow(2));
        for y in 0..SIDE {
            for x in 0..SIDE {
                let here = x == CENTER && y == CENTER;
                let dx = i32::from(x) - i32::from(CENTER);
                let dy = i32::from(y) - i32::from(CENTER);
                let tile = atlas.tile(language, dx, dy);
                let marker = waypoint
                    .filter(|&(tx, ty, _)| (tx, ty) == (x, y))
                    .map(|(_, _, glyph)| glyph);
                let target = marker.is_some() || tile.is_some_and(|t| t.target);
                let explored =
                    !here && !target && tile.is_some() && notes.is_explored([px + dx, py + dy, pz]);
                let tone = if here {
                    Tone::Warn
                } else if target {
                    Tone::Danger
                } else if tile.is_none() {
                    Tone::Muted
                } else {
                    Tone::Plain
                };
                tiles.push(OvermapTile {
                    x,
                    y,
                    glyph: marker.unwrap_or_else(|| {
                        let standing = here.then(|| atlas.standing_symbol()).flatten();
                        standing.unwrap_or_else(|| {
                            tile.map_or(if here { '@' } else { '#' }, |t| t.glyph)
                        })
                    }),
                    tone,
                    fg: if target {
                        Some(1)
                    } else if explored {
                        Some(8)
                    } else {
                        tile.map(|t| t.fg)
                    },
                    bg: if target || explored {
                        None
                    } else {
                        tile.and_then(|t| t.bg)
                    },
                    label: tile.map(|t| t.name.to_owned()),
                    here,
                    target,
                    mapped: here || tile.is_some(),
                });
            }
        }
        return Some(OvermapMini {
            kind: "scenario",
            width: SIDE,
            height: SIDE,
            tiles,
        });
    }
    if let Some(save) = mission.bn_world() {
        let mut tiles = Vec::with_capacity(25);
        for y in 0..5u8 {
            for x in 0..5u8 {
                let here = (u16::from(x), u16::from(y)) == (player.x / 24, player.y / 24);
                let at = crt_core::Point {
                    x: u16::from(x) * 24,
                    y: u16::from(y) * 24,
                };
                let raw_id = save
                    .terrain_on_map(at, world.map())
                    .or_else(|| world.drawn_terrain(at));
                let chart_tile = world.atlas_tile(at);
                let charted = raw_id.is_some_and(|id| {
                    world.chart_shows(
                        [chart_tile[0], chart_tile[1], i32::from(world.elevation())],
                        id,
                    )
                });
                let known = here
                    || charted
                    || save.terrain_on_map(at, world.map()).is_some()
                    || world.remembered(at).is_some()
                    || world.can_see(at);
                let label = raw_id.filter(|_| known).map(|id| {
                    language
                        .named(world.map().catalog(), crt_core::Named::OvermapTerrain, id)
                        .to_owned()
                });
                let glyph = if here {
                    '@'
                } else if charted {
                    '+'
                } else if let Some(text) = &label {
                    text.chars()
                        .find(|ch| !ch.is_whitespace() && !ch.is_control())
                        .unwrap_or('·')
                } else {
                    '?'
                };
                let tone = if here {
                    Tone::Warn
                } else if charted {
                    Tone::Good
                } else if known {
                    Tone::Plain
                } else {
                    Tone::Muted
                };
                tiles.push(OvermapTile {
                    x,
                    y,
                    glyph,
                    tone,
                    fg: None,
                    bg: None,
                    label,
                    here,
                    target: false,
                    mapped: known,
                });
            }
        }
        return Some(OvermapMini {
            kind: "bn",
            width: 5,
            height: 5,
            tiles,
        });
    }
    if mission.campaign.is_none() {
        let valley = mission.valley.as_ref()?;
        let region = &valley.region;
        let here_pos = if mission.in_sector() {
            region.landmark(Site::Shelter).unwrap_or(player)
        } else {
            player
        };
        let here_sector = Overmap::sector_of(here_pos);
        let depot = region.landmark(Site::Depot).unwrap_or(mission.battery);
        let marker = if mission.sector_battery.is_some() {
            region.landmark(Site::Shelter).unwrap_or(mission.battery)
        } else if mission.phase == Phase::FindBattery {
            mission.battery
        } else {
            depot
        };
        let target_sector = Overmap::sector_of(marker);
        let size = REGION_SIZE as u8;
        let mut tiles = Vec::with_capacity(usize::from(size) * usize::from(size));
        for y in 0..size {
            for x in 0..size {
                let p = crt_core::Point {
                    x: u16::from(x),
                    y: u16::from(y),
                };
                let Some(sector) = region.sector(p) else {
                    continue;
                };
                let here = p == here_sector;
                let target = p == target_sector;
                let (glyph, tone) = if here {
                    ('@', Tone::Warn)
                } else if mission.phase == Phase::FindBattery && target {
                    ('*', Tone::Warn)
                } else if mission.phase == Phase::FindBattery
                    && sector.landscape == Landscape::Building(Site::Depot)
                {
                    ('D', Tone::Muted)
                } else {
                    match sector.landscape {
                        Landscape::Building(Site::Shelter) => ('H', Tone::Plain),
                        Landscape::Building(Site::Cabin) => ('C', Tone::Muted),
                        Landscape::Building(Site::Depot) => ('*', Tone::Warn),
                        Landscape::Building(Site::Tower) => ('>', Tone::Good),
                        Landscape::Woods => ('♣', Tone::Good),
                        Landscape::Meadow => ('·', Tone::Muted),
                        Landscape::Bridge if sector.road(Direction::East) => ('╪', Tone::Warn),
                        Landscape::Bridge => ('╫', Tone::Warn),
                        Landscape::River => ('≈', Tone::Good),
                    }
                };
                tiles.push(OvermapTile {
                    x,
                    y,
                    glyph,
                    tone,
                    fg: None,
                    bg: None,
                    label: Some(valley_landscape_label(sector.landscape, language).to_owned()),
                    here,
                    target,
                    mapped: true,
                });
            }
        }
        return Some(OvermapMini {
            kind: "valley",
            width: size,
            height: size,
            tiles,
        });
    }
    let here_coord = mission.region_coord();
    let visited: std::collections::BTreeSet<RegionCoord> = mission.visited_regions().collect();
    let sightings = world.horde_sightings();
    let target_coord = SIDES.into_iter().find_map(|dir| {
        (Some(dir) == game.guide_exit && mission.region_exit(dir).is_some())
            .then(|| here_coord.neighbor(dir))
            .flatten()
    });
    let neighbor_coords: Vec<RegionCoord> = SIDES
        .into_iter()
        .filter_map(|dir| {
            mission
                .region_exit(dir)
                .and_then(|_| here_coord.neighbor(dir))
        })
        .collect();
    let mut tiles = Vec::with_capacity(25);
    for dy in -2i32..=2i32 {
        for dx in -2i32..=2i32 {
            let coord = here_coord
                .x
                .checked_add(dx)
                .zip(here_coord.y.checked_add(dy))
                .map(|(x, y)| RegionCoord::new(x, y));
            let here = coord == Some(here_coord);
            let target = coord.is_some() && coord == target_coord;
            let is_visited = coord.is_some_and(|c| visited.contains(&c));
            let charted = coord.is_some_and(|c| mission.map_shows(c));
            let is_neighbor = coord.is_some_and(|c| neighbor_coords.contains(&c));
            let mapped = here || is_visited || charted || is_neighbor;
            let note = coord.and_then(|c| notes.get(c));
            let sighting = coord.and_then(|c| sightings.iter().find(|s| s.region == c));
            let (glyph, tone) = if here {
                ('@', Tone::Warn)
            } else if let Some(note) = note {
                (note.symbol, Tone::Warn)
            } else if let Some(s) = sighting {
                let g = match s.large {
                    Some(true) => 'Z',
                    Some(false) => 'z',
                    None => '?',
                };
                (g, Tone::Danger)
            } else if is_visited {
                ('●', Tone::Good)
            } else if charted {
                let g = match coord.map(|c| mission.kind_of(c)) {
                    Some(RegionKind::City) => 'C',
                    Some(RegionKind::Road) => 'R',
                    Some(RegionKind::Wilderness) => 'W',
                    _ => 'S',
                };
                (g, Tone::Plain)
            } else if is_neighbor {
                ('+', Tone::Good)
            } else {
                (' ', Tone::Muted)
            };
            let label = note
                .map(|n| n.text.clone())
                .filter(|t| !t.is_empty())
                .or_else(|| {
                    coord
                        .filter(|_| here || is_visited || charted)
                        .map(|c| language.region(mission, c))
                        .map(str::to_owned)
                });
            tiles.push(OvermapTile {
                x: (dx + 2) as u8,
                y: (dy + 2) as u8,
                glyph,
                tone,
                fg: None,
                bg: None,
                label,
                here,
                target,
                mapped,
            });
        }
    }
    Some(OvermapMini {
        kind: "campaign",
        width: 5,
        height: 5,
        tiles,
    })
}

/// The middle of BN's `overlay_<attitude>_sees_player`.
fn watching_mark(rank: crt_core::Rank) -> &'static str {
    match rank {
        crt_core::Rank::Hostile => "hostile",
        crt_core::Rank::Neutral => "neutral",
        crt_core::Rank::Friendly => "friendly",
    }
}

/// game::mon_info colors a name by the difficulty of the kind.
fn danger_color(kind: &crt_core::MonsterDefinition) -> &'static str {
    match kind.difficulty {
        30.. => "red",
        16..=29 => "light_red",
        8..=15 => "white",
        _ if kind.aggression > 0 => "light_gray",
        _ => "dark_gray",
    }
}

fn build_nearby(seen: &Seen, view: &View, edges: &[EdgeCreature]) -> Vec<NearbyEntity> {
    let mission = seen.mission();
    let world = seen.world();
    let here = world.player();
    let zone = world.active_zone();
    let catalog = world.map().catalog();
    let local = |at: crt_core::Point| {
        let dx = i32::from(at.x) - i32::from(here.x);
        let dy = i32::from(at.y) - i32::from(here.y);
        let dist = if mission.scenario_world() {
            crt_core::look_distance(here, at)
        } else {
            here.x.abs_diff(at.x).max(here.y.abs_diff(at.y))
        };
        (dx, dy, dist)
    };
    let monster_entry = |monster: &crt_core::Monster, att, (dx, dy, dist)| {
        let (glyph, _, name) = view.live_monster(mission, monster);
        let (attitude, tone) = match att {
            crt_core::MonsterAttitude::Attack => ("hostile", Tone::Danger),
            crt_core::MonsterAttitude::Friend => ("friendly", Tone::Good),
            _ => ("neutral", Tone::Plain),
        };
        let base_max = monster
            .definition
            .map(|d| d.hp)
            .or_else(|| world.monster_definition(monster.kind).map(|d| d.hp))
            .or_else(|| catalog.zombie_stats(monster.kind).map(|s| s.hp));
        let max_hp = base_max.map(|m| m.max(monster.hp));
        NearbyEntity {
            kind: "monster",
            name: name.to_owned(),
            glyph,
            tone,
            attitude,
            dx,
            dy,
            dist,
            hp: Some(monster.hp),
            max_hp,
            burning: on_fire(world, monster),
            danger: monster
                .definition
                .or_else(|| world.monster_definition(monster.kind))
                .map(danger_color),
            watches: None,
            follower: false,
        }
    };
    let resident_entry = |npc: &crt_core::community::Npc, (dx, dy, dist)| {
        let (attitude, tone) = if npc.hostile {
            ("hostile", Tone::Danger)
        } else {
            ("friendly", Tone::Good)
        };
        NearbyEntity {
            kind: "npc",
            name: view.language.resident_name(world, &npc.name).to_owned(),
            glyph: '@',
            tone,
            attitude,
            dx,
            dy,
            dist,
            hp: Some(npc.hp),
            max_hp: Some(npc.max_hp().max(npc.hp)),
            burning: false,
            danger: None,
            watches: None,
            follower: !npc.hostile && npc.duty == crt_core::community::Duty::Follow,
        }
    };
    let mut list = Vec::new();
    for monster in world.monsters() {
        if monster.hp > 0 && seen.gaze().sees_creature(monster) {
            let entry = monster_entry(
                monster,
                world.monster_attitude(monster),
                local(monster.position),
            );
            list.push(NearbyEntity {
                watches: world
                    .watching_monster(seen.gaze(), monster)
                    .map(watching_mark),
                ..entry
            });
        }
    }
    for npc in world.npcs() {
        if npc.zone == zone && npc.alive() && seen.gaze().sees(npc.position) {
            list.push(NearbyEntity {
                watches: world.watching_resident(npc).map(watching_mark),
                ..resident_entry(npc, local(npc.position))
            });
        }
    }
    for edge in edges {
        // The player and every sprite get the same window padding. Keep
        // offsets signed so a neighbor to the west or north stays there.
        let dx = i32::from(edge.at[0]) - i32::from(here.x);
        let dy = i32::from(edge.at[1]) - i32::from(here.y);
        let offset = (dx, dy, edge.distance);
        list.push(match edge.subject {
            EdgeSubject::Monster {
                monster, attitude, ..
            } => monster_entry(monster, attitude, offset),
            EdgeSubject::Resident(npc) => resident_entry(npc, offset),
        });
    }
    list.sort_by(|a, b| {
        a.dist
            .cmp(&b.dist)
            .then_with(|| a.kind.cmp(b.kind))
            .then_with(|| a.name.cmp(&b.name))
    });
    list
}

/// handle_action_menu in src/action.cpp walks its action IDs in reverse.
/// Stairs already have contextual labels in the regular action list.
fn suggested_actions(
    game: &Session,
    edges: &[crt_core::EdgeSquare<'_>],
    nearby: &[NearbyEntity],
) -> Vec<&'static str> {
    let world = &game.mission.world;
    let here = world.player();
    let mut ids = Vec::new();
    if world.vehicles_enabled() && world.vehicle_at(here).is_some() {
        ids.push("control_vehicle");
    }
    if nearby.iter().any(|actor| actor.attitude == "hostile") && world.wielded_ranged().is_some() {
        ids.push("fire");
    }
    if world.butchery_methods_enabled()
        && world.corpses().any(|body| body.position == here)
        && world.has_cutting_tool()
    {
        ids.push("butcher");
    }
    if !world.mutation_powered("SHELL2") && game.has_adjacent_examine_target(edges) {
        ids.push("examine");
    }
    if !game.door_directions(false).is_empty() {
        ids.push("close");
    }
    if !game.door_directions(true).is_empty() {
        ids.push("open");
    }
    ids
}

fn build_messages(game: &Session, language: Language) -> Vec<LogEntry> {
    let (began, now) = (game.action_start(), game.mission.world.elapsed_moves());
    let mut entries: Vec<LogEntry> = game
        .visible_messages()
        .take(MAX_SNAPSHOT_MESSAGES)
        .map(|(id, entry)| LogEntry {
            id,
            at: entry.at / 100,
            count: entry.count,
            tone: entry.message.tone(),
            age: Age::of(entry.at, began, now),
            text: entry.message.display(&game.mission.world, language),
        })
        .collect();
    // `main_menu::new_character_tab`: a new game opens with its scenario.
    // Row ids start at 1, and the text needs no place in the save.
    if game.mission.scenario_world()
        && entries.len() < MAX_SNAPSHOT_MESSAGES
        && game.whole_history()
    {
        let female = game.mission.character().is_some_and(|p| p.female);
        let context = if female {
            "scen_desc_female"
        } else {
            "scen_desc_male"
        };
        // A chapter of the tutorial tells its own story.
        let chapter = game.course.as_ref().map(|course| course.current().intro);
        let intro = game.character_notes().intro.as_deref();
        let text = match (chapter, intro) {
            (Some([ko, en]), _) => Some(language.text(ko, en).to_owned()),
            (None, Some(intro)) => {
                Some(language.creation_description("scenario", intro, Some(context), female))
            }
            (None, None) => None,
        };
        if let Some(text) = text {
            entries.push(LogEntry {
                id: 0,
                at: 0,
                count: 1,
                tone: Tone::Plain,
                age: Age::of(0, began, now),
                text,
            });
        }
    }
    entries.reverse();
    entries
}

fn build_aim_info(game: &Session, view: &View) -> Option<AimInfo> {
    if game.mode != Mode::Aim {
        return None;
    }
    let cursor = game.aim?;
    let world = &game.mission.world;
    let target = cursor.target;
    let here = world.player();
    let distance = match cursor.offset {
        Some(off) => world.edge_reach_distance(off),
        None => here.x.abs_diff(target.x).max(here.y.abs_diff(target.y)),
    };
    let (weapon, ammo, fire_mode) = if let Some(thrown_id) = cursor.thrown {
        let name = world.instance(thrown_id).map(|it| {
            view.name_of(&game.mission, Some(it.id), it.kind)
                .to_string()
        });
        (
            name,
            None,
            Some(view.language.text("던지기", "Throw").to_owned()),
        )
    } else if cursor.reach {
        let name = world.weapon().map(|kind| {
            view.name_of(&game.mission, world.weapon_instance(), kind)
                .to_string()
        });
        (name, None, None)
    } else if let Some(gun) = world.wielded_ranged() {
        let firing_id = world.firing_weapon_id();
        if let Some(aux) = firing_id.and_then(|id| world.selected_auxiliary(id)) {
            let aux_name = view
                .name_of(&game.mission, Some(aux.mod_id), aux.kind)
                .to_string();
            (
                Some(aux_name),
                Some(format!("{}/{}", aux.rounds, aux.capacity)),
                None,
            )
        } else {
            let wname = view
                .name_of(&game.mission, firing_id, gun.weapon)
                .to_string();
            let ammo_text = view.ammo_text(world, &gun, false);
            let mode = world
                .wielded_fire_mode()
                .map(|m| fire_mode_label(view.language, m).to_owned());
            (Some(wname), Some(ammo_text), mode)
        }
    } else {
        (None, None, None)
    };
    let preview = if cursor.reach {
        if let Some(off) = cursor.offset {
            let line = world.reach_line_offset(off);
            Some(world.reach_preview_offset(off, &line))
        } else {
            let line = world.reach_line(target);
            Some(super::ranged::reach_preview(world, target, &line))
        }
    } else {
        cursor.thrown.is_none().then(|| world.shot_preview(target))
    };
    let blocked = aim_line_blocked(preview.as_ref());
    let (target_name, target_hp) = if let Some(off) = cursor.offset {
        match world.reach_target_offset(off) {
            Some(crt_core::EdgeSubject::Monster { monster, .. }) => {
                let (_, _, name) = view.live_monster(&game.mission, monster);
                (Some(name.to_owned()), Some(monster.hp))
            }
            Some(crt_core::EdgeSubject::Resident(npc)) => (
                Some(view.language.resident_name(world, &npc.name).to_owned()),
                Some(npc.hp),
            ),
            None if world
                .reach_neighbor_at(off)
                .is_some_and(|(id, at)| !world.parked_square_seen(&id, at)) =>
            {
                (
                    Some(view.language.text("보이지 않음", "Out of sight").to_owned()),
                    None,
                )
            }
            None => (None, None),
        }
    } else if let Some(monster) = world
        .monsters()
        .iter()
        .find(|m| m.position == target && world.can_see_monster(m))
    {
        let (_, _, name) = view.live_monster(&game.mission, monster);
        (Some(name.to_owned()), Some(monster.hp))
    } else if let Some(npc) = world.npc_at(target).filter(|_| world.can_see(target)) {
        (
            Some(view.language.resident_name(world, &npc.name).to_owned()),
            Some(npc.hp),
        )
    } else if target == here {
        (
            Some(view.language.text("생존자", "You").to_owned()),
            Some(world.hp()),
        )
    } else if !world.can_see(target) {
        (
            Some(view.language.text("보이지 않음", "Out of sight").to_owned()),
            None,
        )
    } else {
        (None, None)
    };
    let recoil = (!cursor.reach && cursor.thrown.is_none()).then(|| world.target_recoil(target));
    let max_range = if let Some(thrown_id) = cursor.thrown {
        world.throw_range(thrown_id)
    } else if cursor.reach {
        preview
            .as_ref()
            .and_then(|r| r.as_ref().ok().map(|p| p.range))
    } else {
        preview
            .as_ref()
            .and_then(|r| r.as_ref().ok().map(|p| p.range))
            .or_else(|| world.wielded_ranged().map(|g| g.range))
    };
    let hint = match &preview {
        Some(Err(outcome)) => view.shot_error(world, *outcome).to_owned(),
        _ => view
            .language
            .text(
                "X 조준점 · • 예상 경로 · × 장애물",
                "X target · • flight path · × obstacle",
            )
            .to_owned(),
    };
    Some(AimInfo {
        weapon,
        ammo,
        fire_mode,
        recoil,
        distance,
        max_range,
        target_name,
        target_hp,
        blocked,
        hint,
    })
}

fn build_guide_label(game: &Session, language: Language) -> Option<String> {
    if !game.guide || game.mission.scenario_world() {
        return None;
    }
    if let Some(dir) = game.guide_exit {
        let label = match dir {
            Direction::East => language.text("동쪽 출구 (> 이동)", "East exit (> walk)"),
            Direction::South => language.text("남쪽 출구 (> 이동)", "South exit (> walk)"),
            Direction::West => language.text("서쪽 출구 (> 이동)", "West exit (> walk)"),
            Direction::North => language.text("북쪽 출구 (> 이동)", "North exit (> walk)"),
            _ => language.text("출구 (> 이동)", "Exit (> walk)"),
        };
        return Some(label.to_owned());
    }
    if game.guide_stair.is_some() {
        return Some(
            language
                .text("계단 안내 (> 이동)", "Stairs guide (> walk)")
                .to_owned(),
        );
    }
    if game.mission.valley.is_some() && game.mission.campaign.is_none() {
        return Some(
            language
                .text("목표 경로 안내 중", "Objective guide active")
                .to_owned(),
        );
    }
    None
}

fn build_character_sheet(
    game: &Session,
    view: &View,
    language: Language,
) -> Option<Box<CharacterSheet>> {
    if game.mode != Mode::Character {
        return None;
    }
    let mission = &game.mission;
    let world = &mission.world;
    let profile = mission.character()?;
    let training = mission.training()?;
    let controlled = world.controlled_companion();
    let data = world.map().catalog();

    let (name, profession, sex, trait_ids): (String, String, String, Vec<&str>) =
        if let Some(body) = &controlled {
            (
                language.resident_name(world, &body.name).to_owned(),
                String::new(),
                language
                    .text("동료 몸 조종 중", "Controlling companion")
                    .to_owned(),
                body.traits.iter().map(|id| id.as_ref()).collect(),
            )
        } else {
            let title_text = language.profession_title(&profile.title, profile.female);
            let prof_name = language.named(data, crt_core::Named::Profession, &profile.profession);
            let prof_label = if mission.survivor_name().is_some() {
                title_text.to_owned()
            } else if profile.title == profile.profession
                || title_text.is_empty()
                || (prof_name != title_text && prof_name != profile.profession)
            {
                prof_name.to_owned()
            } else {
                title_text.to_owned()
            };
            let sex_label = if profile.female {
                language.text("여성", "Female")
            } else {
                language.text("남성", "Male")
            };
            (
                mission.survivor_name().unwrap_or(title_text).to_owned(),
                prof_label,
                sex_label.to_owned(),
                super::character::survivor_trait_ids(world, profile),
            )
        };
    let scenario = language
        .named(data, crt_core::Named::Scenario, &profile.scenario)
        .to_owned();
    let location = language
        .named(data, crt_core::Named::StartLocation, &profile.location)
        .to_owned();
    let stats = build_stats(game)?;

    let thermal_parts = world.exposure().and_then(|e| e.parts.as_ref());
    let part_thermal = |part: BodyPart| -> Option<(String, Tone)> {
        let parts = thermal_parts?;
        let idx = thermal_part_for(part) as usize;
        let entry = parts.get(idx).copied()?;
        thermal_status(entry, language).map(|t| (t.label, t.tone))
    };
    let mut encumbrance = Vec::with_capacity(9);
    for (label, bp) in [
        (language.body_part(BodyPart::Head), BodyPart::Head),
        (language.body_part(BodyPart::Eyes), BodyPart::Eyes),
        (language.body_part(BodyPart::Torso), BodyPart::Torso),
        (language.body_part(BodyPart::ArmL), BodyPart::ArmL),
        (language.body_part(BodyPart::ArmR), BodyPart::ArmR),
    ] {
        let thermal = part_thermal(bp);
        encumbrance.push(EncumbPart {
            label: label.to_owned(),
            encumb: world.clothing_encumbrance(bp),
            layers: None,
            warmth_label: thermal.as_ref().map(|t| t.0.clone()),
            warmth_tone: thermal.map(|t| t.1),
            warmth: None,
        });
    }
    for (ko, en, side) in [
        ("왼손", "L hand", Side::Left),
        ("오른손", "R hand", Side::Right),
    ] {
        encumbrance.push(EncumbPart {
            label: language.text(ko, en).to_owned(),
            encumb: world.hand_encumbrance(side),
            layers: None,
            warmth_label: None,
            warmth_tone: None,
            warmth: None,
        });
    }
    for bp in [BodyPart::LegL, BodyPart::LegR] {
        let thermal = part_thermal(bp);
        encumbrance.push(EncumbPart {
            label: language.body_part(bp).to_owned(),
            encumb: world.clothing_encumbrance(bp),
            layers: None,
            warmth_label: thermal.as_ref().map(|t| t.0.clone()),
            warmth_tone: thermal.map(|t| t.1),
            warmth: None,
        });
    }

    let sites = if mission.scenario_world() && world.natural_body() {
        sheet_notes::sites(world)
    } else {
        Vec::new()
    };
    if !sites.is_empty() {
        encumbrance = sites
            .iter()
            .map(|&row| EncumbPart {
                label: sheet_notes::site_name(language, row).to_owned(),
                encumb: row.burden,
                layers: Some(row.layers),
                warmth_label: None,
                warmth_tone: None,
                warmth: row.warmth,
            })
            .collect();
    }

    let injuries = world.injuries();
    let needs_opt = world.needs();
    let exposure_opt = world.exposure();
    let speed_penalty = injuries.map_or(0, crt_core::Injuries::speed_penalty)
        + needs_opt.map_or(0, crt_core::Needs::speed_penalty)
        + exposure_opt.map_or(0, crt_core::Exposure::speed_penalty);
    let speed = SpeedSheet {
        move_cost: world.movement_cost(MOVES_PER_TURN, false, world.is_running()),
        current_speed: world.speed(),
        pain: injuries.map_or(0, crt_core::Injuries::pain),
        morale: training.effective_morale(),
        focus: training.focus,
        effective_focus: world.effective_focus(),
        speed_penalty,
    };

    let bionics: Vec<BionicRow> = world
        .installed_bionics()
        .map(|(b, count)| BionicRow {
            name: language.bionic_name(data, &b.id).to_owned(),
            active: world.bionic_active(&b.id),
            count,
        })
        .collect();

    let perks = world
        .perks()
        .filter_map(|id| language.perk_summary(data, id))
        .collect();
    let mut effects: Vec<EffectRow> = world
        .native_modifiers()
        .filter(|effect| !super::effects::is_hidden(effect.id))
        .map(|effect| EffectRow {
            name: super::effects::name(language, effect.id, effect.intensity).to_owned(),
            part: (effect.part != "num_bp")
                .then(|| super::effects::part(language, effect.part).to_owned()),
            intensity: effect.intensity.into(),
            duration: u32::try_from(effect.remaining_moves.div_ceil(u64::from(MOVES_PER_TURN)))
                .ok()
                .filter(|&secs| secs > 0)
                .map(|secs| super::needs::format_duration(language, secs)),
        })
        .collect();
    for (id, intensity) in super::effects::extra_relic_effects(world) {
        effects.push(EffectRow {
            name: super::effects::relic_name(language, data, &id, intensity),
            part: None,
            intensity,
            duration: None,
        });
    }
    for (id, intensity, secs) in super::effects::extra_spell_effects(world, data) {
        effects.push(EffectRow {
            name: super::effects::relic_name(language, data, id, intensity),
            part: None,
            intensity,
            duration: Some(super::needs::format_duration(language, secs)),
        });
    }
    if let Some(addictions) = world.addictions() {
        for entry in addictions.values().filter(|e| world.has_addiction(&e.kind)) {
            let Some(name) = language.addiction_name(data, &entry.kind) else {
                continue;
            };
            effects.push(EffectRow {
                name: format!("{name} {}", language.text("중독", "addiction")),
                part: None,
                intensity: entry.intensity,
                // A dose delays withdrawal, but the addiction outlives the dose.
                duration: u32::try_from(entry.sated_secs)
                    .ok()
                    .filter(|&secs| secs > 0)
                    .map(|secs| {
                        let time = super::needs::format_duration(language, secs);
                        if language.korean() {
                            format!("{time} 동안 금단 억제")
                        } else {
                            format!("Sated for {time}")
                        }
                    }),
            });
        }
    }

    #[cfg(feature = "lua")]
    let skill_prompt = game.lua_skill_selection().and_then(|id| {
        if let Ok(offer) = world.lua_skill_info(id) {
            if !offer.handled {
                return None;
            }
            let mut lines = offer.widget;
            if let Some(text) = offer.popup.filter(|_| offer.question.is_none()) {
                lines.push(text);
            }
            return Some(SkillPrompt {
                lines,
                question: offer.question,
            });
        }
        Some(SkillPrompt {
            lines: vec![language
                .text(
                    "이 기술에는 사용할 수 없습니다.",
                    "No action for this skill.",
                )
                .to_owned()],
            question: None,
        })
    });
    #[cfg(not(feature = "lua"))]
    let skill_prompt = None;
    let sheet_skills = if mission.scenario_world() {
        game.character_notes().skills.as_slice()
    } else {
        &[]
    };
    let known = |id: &str| sheet_skills.iter().find(|skill| skill.id == id);
    let athletics = world.skill("swimming");
    let notes = SheetNotes {
        stats: if mission.scenario_world() {
            sheet_notes::stats(world, language, &stats)
        } else {
            Vec::new()
        },
        encumbrance: sites
            .iter()
            .map(|&row| sheet_notes::burden(language, row, athletics))
            .collect(),
        traits: trait_ids
            .iter()
            .map(|id| language.mutation_desc(data, id).unwrap_or_default())
            .collect(),
        bionics: world
            .installed_bionics()
            .map(|(b, _)| {
                let context = b.description_context.as_deref();
                language.creation_description("bionic", &b.description, context, false)
            })
            .collect(),
        skills: game
            .character_skills()
            .into_iter()
            .map(|id| {
                known(id).map_or_else(String::new, |skill| {
                    language.creation_description("skill", &skill.description, None, false)
                })
            })
            .collect(),
    };
    let skills = game
        .character_skills()
        .into_iter()
        .map(|id| SkillRow {
            group: known(id).and_then(|skill| {
                Some(match skill.group {
                    0 => language.text("근접 기술", "Melee skills"),
                    1 => language.text("원거리 기술", "Ranged skills"),
                    2 => language.text("제작 기술", "Crafting skills"),
                    3 => language.text("상호작용 기술", "Interaction skills"),
                    4 => language.text("사회 기술", "Social skills"),
                    _ => return None,
                })
            }),
            training: training.is_training(id),
            name: language.skill(id).to_owned(),
            level: world.bio_cqb_skill(id, training.level(id)),
            rating: super::character::skill_rating(world, id),
            practice: training.practice.get(id).copied().unwrap_or(0),
            required: training.required(id),
        })
        .collect();

    let morale_causes: Vec<MoraleCauseRow> = game
        .mood_causes()
        .into_iter()
        .map(|source| {
            let template = language.morale(&source.kind, data);
            let label = if template.contains('%') {
                let item_name = match &source.subject {
                    crt_core::character::MoraleSubject::Item(id) => data
                        .item_kind(id)
                        .map_or(id.as_str(), |kind| view.item(mission, kind).1),
                    _ => language.text("무언가", "something"),
                };
                crate::translate::format_printf(template, &[item_name])
            } else {
                template.to_owned()
            };
            MoraleCauseRow {
                label,
                points: source.points,
            }
        })
        .collect();

    Some(Box::new(CharacterSheet {
        can_train: controlled.is_none() && !mission.phase.finished(),
        page: game.character_page,
        offset: game.character_offset,
        skill_prompt,
        name,
        profession,
        scenario,
        location,
        sex,
        age: profile.age,
        height_cm: mission
            .character_options()
            .filter(|_| controlled.is_none())
            .and_then(|o| o.height_cm),
        total_xp: training.experience,
        stat_points: world
            .stat_growth()
            .filter(|g| g.enabled)
            .map(|_| world.free_stat_points()),
        stats,
        encumbrance,
        speed,
        traits: trait_ids
            .iter()
            .map(|id| language.mutation_name(data, id).to_owned())
            .collect(),
        trait_colors: trait_ids
            .iter()
            .map(|id| super::character::trait_color(data, id))
            .collect(),
        perks,
        bionics,
        effects,
        skills,
        morale_causes,
        notes,
    }))
}

impl Snapshot {
    #[cfg(any(test, feature = "graphics"))]
    pub fn new(game: &Session, status: Status, language: Language) -> Self {
        Self::build(game, status, language, false, None, None)
    }

    /// Inspect and encode the same set of squares for each viewer.
    pub(crate) fn web_scene(&self, spectator: bool) -> &Scene {
        if spectator {
            self.spectator_scene.as_deref().unwrap_or(&self.scene)
        } else {
            &self.scene
        }
    }

    #[cfg(test)]
    pub fn for_web(game: &Session, status: Status, language: Language) -> Self {
        Self::build(game, status, language, true, None, None)
    }

    pub(crate) fn for_web_cached(
        game: &Session,
        status: Status,
        language: Language,
        world_views: &mut Vec<CachedWorldView>,
        recipe_fresh: &mut super::crafting::browser::RecipeFreshCache,
        next_scene_gen: &mut u64,
    ) -> Self {
        Self::build(
            game,
            status,
            language,
            true,
            Some((world_views, next_scene_gen)),
            Some(recipe_fresh),
        )
    }

    fn build(
        game: &Session,
        status: Status,
        language: Language,
        web: bool,
        world_cache: Option<(&mut Vec<CachedWorldView>, &mut u64)>,
        recipe_fresh: Option<&mut super::crafting::browser::RecipeFreshCache>,
    ) -> Self {
        crate::translate::Tongue::with_message_korean(language, || {
            Self::build_inner(game, status, language, web, world_cache, recipe_fresh)
        })
    }

    fn build_inner(
        game: &Session,
        mut status: Status,
        language: Language,
        web: bool,
        mut world_cache: Option<(&mut Vec<CachedWorldView>, &mut u64)>,
        recipe_fresh: Option<&mut super::crafting::browser::RecipeFreshCache>,
    ) -> Self {
        if let Some(route) = &mut status.route {
            let text = route.stop_text.as_ref();
            route.stop_question = text.map(|text| text.text(language).to_owned());
        }
        let view = View {
            language,
            color: false,
        };
        let size = if web && game.mode == Mode::Overmap && game.mission.scenario_world() {
            let [cols, rows] = game.web_overmap_grid();
            (cols + 21, rows + 5)
        } else {
            (84, SCREEN_ROWS)
        };
        let cached_pos = world_cache.as_ref().filter(|_| web).and_then(|(views, _)| {
            views
                .iter()
                .position(|entry| entry.key.matches(game, &status, language))
        });

        let (
            prepared,
            mut screen,
            scene,
            spectator_scene,
            nearby,
            suggested_actions,
            grabbed,
            injuries_alert,
            aim,
            guide,
            overmap_mini,
            flames,
            healing,
            blast_toll,
            trap,
            vehicle,
            visuals,
            log_now,
            heard,
        ) = if let (Some(pos), Some((views, next_gen))) = (cached_pos, world_cache.as_mut()) {
            let cached = &views[pos];
            if let Some(window) = cached.scene.window {
                if let Some(route) = status.route.as_mut().filter(|_| !status.window_route) {
                    window.translate(&mut route.target);
                    route.steps.iter_mut().for_each(|at| window.translate(at));
                }
            }
            let panel_wants_edges = game.panel().is_some_and(|menu| {
                menu.id == crate::controls::look::PANEL.id
                    || menu.id == crate::controls::look::EXAMINE.id
                    || menu.id == crate::controls::look::LIST_ITEMS.id
            });
            let may_need_suggested = game.mode == Mode::Move
                && game.mission.scenario_world()
                && !game.mission.phase.finished()
                && game.question.is_none()
                && status.slots.selected.is_none()
                && status.route.is_none();
            let edges = if panel_wants_edges || may_need_suggested {
                game.mission.scenario_maps().map_or_else(Vec::new, |maps| {
                    game.mission.world.gaze().scenario_edges(maps)
                })
            } else {
                Vec::new()
            };
            let creatures = if panel_wants_edges && !edges.is_empty() {
                game.mission.world.creatures_on_edges(&edges)
            } else {
                Vec::new()
            };
            let prepared = panels::PreparedPanel::with_edges(
                game,
                language,
                panel_wants_edges.then_some(super::look::VisibleEdges {
                    creatures: &creatures,
                    squares: &edges,
                }),
            );
            let screen = View {
                language,
                color: true,
            }
            .screen_without_map_with(game, size.0, size.1, &prepared);
            let actions_for_suggested = if may_need_suggested {
                language.choices_with(game, prepared.list.as_ref())
            } else {
                Vec::new()
            };
            let suggested_actions = if may_need_suggested
                && actions_for_suggested
                    .iter()
                    .any(|row| matches!(row.pick, crate::client::Command::Open { .. }))
            {
                suggested_actions(game, &edges, &cached.nearby_all)
            } else {
                Vec::new()
            };
            let mut scene = cached.scene.clone();
            if prepared.marks != cached.prepared_marks {
                scene.marks.truncate(cached.base_marks_len);
                scene.marks.extend(prepared.marks.iter().copied());
                scene.marks.extend(cached.edge_highlights.iter().copied());
                if let Some(at) = game
                    .look_cursor()
                    .and_then(|cursor| cursor.edge)
                    .and_then(|edge| scene.window?.margin(edge, &game.mission))
                {
                    if let Some(frame) = scene.marks.last_mut() {
                        frame.at = at;
                    }
                    scene.focus = Some(at);
                }
                scene.gen = alloc_scene_gen(next_gen);
            }
            (
                prepared,
                screen,
                scene,
                cached.spectator_scene.clone(),
                cached.nearby.clone(),
                suggested_actions,
                cached.grabbed.clone(),
                cached.injuries_alert.clone(),
                cached.aim.clone(),
                cached.guide.clone(),
                cached.overmap_mini.clone(),
                cached.flames.clone(),
                cached.healing.clone(),
                cached.blast_toll.clone(),
                cached.trap.clone(),
                cached.vehicle.clone(),
                cached.visuals,
                cached.log_now,
                cached.heard.clone(),
            )
        } else {
            let seen = Seen::new(game);
            let edges = game
                .mission
                .scenario_maps()
                .filter(|_| web)
                .map_or_else(Vec::new, |maps| seen.gaze().scenario_edges(maps));
            let creatures = if edges.is_empty() {
                Vec::new()
            } else {
                seen.world().creatures_on_edges(&edges)
            };
            let prepared = panels::PreparedPanel::with_edges(
                game,
                language,
                web.then_some(super::look::VisibleEdges {
                    creatures: &creatures,
                    squares: &edges,
                }),
            );
            let screen = View {
                language,
                color: true,
            }
            .screen_without_map_with(game, size.0, size.1, &prepared);
            let mut scene = Scene::new(&seen);
            scene.flashes = Flashes::new(&seen, &view);
            // The browser has a clock of its own for the hints.
            scene.marks.extend(panels::goal_mark(game).filter(|_| !web));
            let base_marks_len = scene.marks.len();
            scene.marks.extend(prepared.marks.iter().copied());
            scene.focus = scene.focus.or(game.map_cursor().map(|cursor| cursor.at));
            let actions_probe = if web
                && game.mode == Mode::Move
                && game.mission.scenario_world()
                && !game.mission.phase.finished()
                && game.question.is_none()
                && status.slots.selected.is_none()
                && status.route.is_none()
            {
                Some(language.choices_with(game, prepared.list.as_ref()))
            } else {
                None
            };
            let nearby_all = build_nearby(&seen, &view, &creatures);
            let suggested_actions = if actions_probe.as_ref().is_some_and(|actions| {
                actions
                    .iter()
                    .any(|row| matches!(row.pick, crate::client::Command::Open { .. }))
            }) {
                suggested_actions(game, &edges, &nearby_all)
            } else {
                Vec::new()
            };
            let mut nearby = nearby_all.clone();
            nearby.truncate(MAX_SNAPSHOT_NEARBY);
            let mut edge_highlights = Vec::new();
            if web {
                let highlights = game.edge_targets(&edges);
                let lower = game
                    .mission
                    .scenario_maps()
                    .map_or_else(Vec::new, |maps| seen.gaze().edge_openings(maps, &edges));
                scene.extend_for_web(&seen, &mut status, edges, &lower);
                scene.connect_memory(seen.mission().world.map().catalog());
                if let Some(window) = scene.window {
                    edge_highlights.extend(
                        highlights
                            .into_iter()
                            .filter_map(|at| window.project(at))
                            .map(panels::target_mark),
                    );
                    scene.marks.extend(edge_highlights.iter().copied());
                }
                if let Some(at) = game
                    .look_cursor()
                    .and_then(|cursor| cursor.edge)
                    .and_then(|edge| scene.window?.margin(edge, &game.mission))
                {
                    // PreparedPanel appends the cursor frame after all other marks.
                    if let Some(frame) = scene.marks.last_mut() {
                        debug_assert_eq!(Some(frame.at), scene.focus);
                        frame.at = at;
                    }
                    scene.focus = Some(at);
                }
            }
            let mut spectator_scene = game
                .panel()
                .filter(|menu| web && menu.id == crate::controls::look::PANEL.id)
                .and_then(|menu| menu.cursor.or(menu.return_look))
                .filter(|cursor| cursor.dz != 0)
                .and_then(|cursor| scene.look_floor(&seen, cursor.dz))
                .map(|projected| {
                    let mut active = std::mem::replace(&mut scene, projected);
                    if let Some(focus) = active.focus.take() {
                        if active.marks.last().is_some_and(|mark| mark.at == focus) {
                            active.marks.pop();
                        }
                    }
                    Box::new(active)
                });
            let grabbed = game.mission.world.grabbed().then(|| {
                if game.mission.scenario_world() {
                    language.text(
                        "붙잡힘! 이동 또는 . 으로 탈출 시도",
                        "Grabbed! Move or press . to break free",
                    )
                } else {
                    language.text("붙잡힘! @ → G 탈출", "Grabbed! @ → G break free")
                }
                .to_owned()
            });
            let injuries_alert = game.mission.world.injuries().and_then(|inj| {
                let (mut bleed, mut bites, mut fractures, mut infected) = (0_u32, 0_u8, 0_u8, 0_u8);
                for (_, s) in inj.parts() {
                    bleed += u32::from(s.bleeding);
                    bites += u8::from(s.bitten);
                    fractures += u8::from(s.fractured);
                    infected += u8::from(s.infected);
                }
                format_injury_alert(language, bleed, bites, fractures, infected)
            });
            let aim = build_aim_info(game, &view);
            let guide = build_guide_label(game, language);
            let overmap_mini =
                build_overmap_mini(game, language, &game.map_notes, game.overmap_waypoint);
            let flames = view.flame_line(&game.mission, 95);
            let healing = view
                .sunburn_line(&game.mission, 95)
                .or_else(|| view.healing_line(&game.mission, 95));
            let blast_toll = view.toll_line(&game.mission, 95);
            let trap = view.trap_feedback(&game.mission, 95);
            let vehicle = view.vehicle_feedback(&game.mission, 95);
            let visuals = game.mission.world.visuals_active();
            let log_now = (web && game.mission.scenario_world())
                .then(|| game.mission.world.elapsed_moves() / 100);
            let heard = heard_for(game);
            if let Some((views, next_gen)) = world_cache.as_mut() {
                let key = WorldViewKey::of(game, &status, language);
                scene.gen = alloc_scene_gen(next_gen);
                if let Some(spectator) = spectator_scene.as_deref_mut() {
                    spectator.gen = alloc_scene_gen(next_gen);
                }
                let entry = CachedWorldView {
                    key,
                    base_marks_len,
                    prepared_marks: prepared.marks.clone(),
                    edge_highlights,
                    scene: scene.clone(),
                    spectator_scene: spectator_scene.clone(),
                    nearby: nearby.clone(),
                    nearby_all,
                    overmap_mini: overmap_mini.clone(),
                    heard: heard.clone(),
                    flames: flames.clone(),
                    healing: healing.clone(),
                    blast_toll: blast_toll.clone(),
                    trap: trap.clone(),
                    vehicle: vehicle.clone(),
                    grabbed: grabbed.clone(),
                    injuries_alert: injuries_alert.clone(),
                    aim: aim.clone(),
                    guide: guide.clone(),
                    visuals,
                    log_now,
                };
                if let Some(pos) = views.iter().position(|old| old.key.language == language) {
                    views[pos] = entry;
                } else {
                    if views.len() >= 2 {
                        views.remove(0);
                    }
                    views.push(entry);
                }
            }
            (
                prepared,
                screen,
                scene,
                spectator_scene,
                nearby,
                suggested_actions,
                grabbed,
                injuries_alert,
                aim,
                guide,
                overmap_mini,
                flames,
                healing,
                blast_toll,
                trap,
                vehicle,
                visuals,
                log_now,
                heard,
            )
        };
        // The terminal fits a single row. The web map needs the whole
        // warning to substitute the current bindings for both shortcuts.
        if let Some(Notice::Kept(message)) = &game.notice {
            // Surface `Said` refusals in panels and vehicle controls as well as on the map (#395).
            if web
                && matches!(game.mode, Mode::Move | Mode::Panel | Mode::Vehicle)
                && game.refused.flatten().is_none()
                && message.tone() == Tone::Warn
            {
                screen.notice = Some(message.line(&game.mission.world, language));
            }
        }
        let actions = language.choices_with(game, prepared.list.as_ref());
        let scrollable = scrollable_with(game, prepared.has_rows);
        let hud = Hud::new(game, &screen, &view, language);
        // These are independent. A note search can be active while the
        // sidebar is already displaying a private waypoint or explored tile.
        let viewing_chart = game.mode == Mode::Overmap && !game.start_menu_visible();
        let private_center = web
            && viewing_chart
            && game.mission.scenario_world()
            && game.spectator_overmap_center() != game.overmap_center();
        let public_chart = overmap_mini
            .as_ref()
            .filter(|map| match map.kind {
                "campaign" => !game.map_notes.is_empty(),
                "scenario" => {
                    private_center
                        || game.overmap_waypoint.is_some()
                        || game.map_notes.has_explored_in(
                            game.overmap_player(),
                            [u16::from(map.width), u16::from(map.height)],
                        )
                }
                _ => false,
            })
            .map(|map| {
                let notes = crate::map_notes::MapNotes::default();
                let chart =
                    (viewing_chart && (map.kind == "campaign" || private_center)).then(|| {
                        let view = View {
                            language,
                            color: true,
                        };
                        let lines = if private_center {
                            view.scenario_chart(
                                game,
                                size.0,
                                size.1,
                                game.spectator_overmap_center(),
                                None,
                            )
                        } else {
                            view.campaign_map_with_notes(game, size.0, size.1, &notes)
                        };
                        screen.with_chart(game, lines)
                    });
                Box::new(PublicChart {
                    screen: chart,
                    mini: build_overmap_mini(game, language, &notes, None),
                })
            });
        let messages = build_messages(game, language);
        let character_sheet = if web && game.mode != Mode::Character {
            None
        } else {
            build_character_sheet(game, &view, language)
        };
        Self {
            language,
            mode: game.mode,
            action: game.action_number(),
            question: question::prompt(game, language).or_else(|| view.meal_question(game)),
            goals: tutorial::GoalPanel::new(game, language, web),
            status,
            map: map_mode(game),
            editing: game.editing(),
            item_action: game.shown_item_action(),
            trade: view.trade_sheet(game).map(Box::new),
            trade_edit: game
                .community
                .trade_editor(&game.mission.world)
                .map(|(editor, text)| panels::EditView {
                    editor,
                    label: language.text("거래 물품 검색", "Filter trade items").into(),
                    text: text.into(),
                    limit: crate::controls::CommunityMenu::TRADE_FILTER_LIMIT,
                    char_limit: None,
                }),
            scrollable,
            scene,
            spectator_scene,
            hud,
            screen,
            actions,
            suggested_actions,
            navigation: language.navigation(game),
            list: prepared.list,
            flames,
            healing,
            blast_toll,
            trap,
            vehicle,
            grabbed,
            injuries_alert,
            aim,
            guide,
            visuals,
            overmap_mini,
            public_chart,
            map_notes: (web && game.scenario_chart_open()).then(|| {
                let grid = game.web_overmap_grid();
                let atlas = super::campaign::ScenarioAtlas::charted(game);
                let mut sheet = game
                    .map_notes
                    .sheet(
                        game.overmap_center(),
                        game.overmap_player(),
                        grid,
                        game.overmap_waypoint,
                        language,
                    )
                    .with_travel(&game.map_travel);
                sheet.vehicles = atlas.vehicle_marks(language, game.overmap_center(), grid);
                sheet
                    .with_mark_cells(grid, |at| {
                        atlas.tile_at(language, at, 0, 0).map(|tile| tile.target)
                    })
                    .with_search(game.overmap_search.as_deref())
            }),
            chart_tiles: (web && game.mode == Mode::Overmap && game.mission.scenario_world())
                .then(|| Box::new(super::chart::ChartTiles::new(game, language))),
            look_sheet: web
                .then(|| super::look::sheet::sheet(game, language))
                .flatten()
                .map(Box::new),
            journal: web
                .then(|| super::community::journal_sheet(game, language))
                .flatten()
                .map(Box::new),
            log_now,
            powers: web
                .then(|| super::power_sheet::sheet(game, language))
                .flatten()
                .map(Box::new),
            nearby,
            messages,
            character_sheet,
            inventory: if web {
                view.inventory_sheet(game)
            } else {
                None
            },
            construction: if game.homestead.browsing() {
                view.construction_sheet(game)
            } else {
                None
            },
            recipes: if web && game.crafting.browsing() {
                view.recipe_sheet_cached(game, recipe_fresh)
            } else {
                None
            },
            heard,
        }
    }
}

fn alloc_scene_gen(next_scene_gen: &mut u64) -> u64 {
    *next_scene_gen = next_scene_gen.wrapping_add(1).max(1);
    *next_scene_gen
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct LookCursorKey {
    at: crt_core::Point,
    area: bool,
    anchor: Option<crt_core::Point>,
    edge: Option<[i16; 2]>,
    dz: i8,
}

impl LookCursorKey {
    fn from_cursor(cursor: crate::controls::panels::MapCursor) -> Self {
        Self {
            at: cursor.at,
            area: cursor.area,
            anchor: cursor.anchor,
            edge: cursor.edge,
            dz: cursor.dz,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct TurretAimKey {
    target: crt_core::Point,
    turrets: Vec<(u32, usize)>,
    group: bool,
    lines: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct WorldViewKey {
    language: Language,
    action: u64,
    elapsed_moves: u64,
    sight_epoch: u64,
    sound_epoch: u64,
    map_topology_epoch: u64,
    zone: String,
    elevation: i8,
    player: crt_core::Point,
    facing: Option<Direction>,
    face_left: bool,
    phase: Phase,
    seed: Option<u64>,
    in_aim_mode: bool,
    in_open_close_mode: bool,
    choosing_adjacent: bool,
    aim: Option<crate::controls::AimCursor>,
    look_cursor: Option<LookCursorKey>,
    map_cursor: Option<LookCursorKey>,
    look_panel_dz: Option<i8>,
    turret_aim: Option<TurretAimKey>,
    route: Option<(crt_core::Point, Vec<crt_core::Point>, bool)>,
    window_route: bool,
    guide_exit: Option<Direction>,
    guide_stair: Option<crt_core::Point>,
    overmap_waypoint: Option<[i32; 3]>,
    overmap_player: [i32; 3],
    map_notes: crate::map_notes::MapNotes,
    autodrive_mark: Option<super::marks::Mark>,
}

impl WorldViewKey {
    fn matches(&self, game: &Session, status: &Status, language: Language) -> bool {
        let world = &game.mission.world;
        let look_panel_dz = game
            .panel()
            .filter(|menu| menu.id == crate::controls::look::PANEL.id)
            .and_then(|menu| menu.cursor.or(menu.return_look))
            .map(|cursor| cursor.dz);
        if self.language != language
            || self.action != game.action_number()
            || self.elapsed_moves != world.elapsed_moves()
            || self.sight_epoch != world.sight_epoch()
            || self.sound_epoch != world.sound_epoch()
            || self.map_topology_epoch != world.map_topology_epoch()
            || self.zone != world.active_zone()
            || self.elevation != world.elevation()
            || self.player != world.player()
            || self.facing != world.facing()
            || self.face_left != world.face_left()
            || self.phase != game.mission.phase
            || self.seed != game.mission.seed()
            || self.in_aim_mode != (game.mode == Mode::Aim)
            || self.in_open_close_mode != matches!(game.mode, Mode::Open | Mode::Close)
            || self.choosing_adjacent != game.choosing_adjacent()
            || self.aim != game.aim
            || self.look_panel_dz != look_panel_dz
            || self.window_route != status.window_route
            || self.guide_exit != game.guide_exit
            || self.guide_stair != game.guide_stair
            || self.overmap_waypoint != game.overmap_waypoint
            || self.overmap_player != game.overmap_player()
            || self.look_cursor != game.look_cursor().map(LookCursorKey::from_cursor)
            || self.map_cursor != game.map_cursor().map(LookCursorKey::from_cursor)
            || self.autodrive_mark != panels::autodrive_mark(game)
        {
            return false;
        }
        let route_matches = match (&self.route, &status.route) {
            (None, None) => true,
            (Some((target, steps, moving)), Some(r)) => {
                *target == r.target && *moving == r.moving && steps.as_slice() == r.steps.as_slice()
            }
            _ => false,
        };
        if !route_matches {
            return false;
        }
        let turret_matches = match (&self.turret_aim, game.turret_aim()) {
            (None, None) => true,
            (Some(k), Some(aim)) => {
                k.target == aim.target
                    && k.group == aim.group
                    && k.lines == aim.lines
                    && k.turrets.len() == aim.turrets.len()
                    && k.turrets
                        .iter()
                        .zip(&aim.turrets)
                        .all(|(&(v, p), t)| v == t.vehicle && p == t.part)
            }
            _ => false,
        };
        turret_matches && self.map_notes == game.map_notes
    }

    fn of(game: &Session, status: &Status, language: Language) -> Self {
        let world = &game.mission.world;
        let look_panel_dz = game
            .panel()
            .filter(|menu| menu.id == crate::controls::look::PANEL.id)
            .and_then(|menu| menu.cursor.or(menu.return_look))
            .map(|cursor| cursor.dz);
        Self {
            language,
            action: game.action_number(),
            elapsed_moves: world.elapsed_moves(),
            sight_epoch: world.sight_epoch(),
            sound_epoch: world.sound_epoch(),
            map_topology_epoch: world.map_topology_epoch(),
            zone: world.active_zone().to_owned(),
            elevation: world.elevation(),
            player: world.player(),
            facing: world.facing(),
            face_left: world.face_left(),
            phase: game.mission.phase,
            seed: game.mission.seed(),
            in_aim_mode: game.mode == Mode::Aim,
            in_open_close_mode: matches!(game.mode, Mode::Open | Mode::Close),
            choosing_adjacent: game.choosing_adjacent(),
            aim: game.aim,
            look_cursor: game.look_cursor().map(LookCursorKey::from_cursor),
            map_cursor: game.map_cursor().map(LookCursorKey::from_cursor),
            look_panel_dz,
            turret_aim: game.turret_aim().map(|aim| TurretAimKey {
                target: aim.target,
                turrets: aim
                    .turrets
                    .into_iter()
                    .map(|t| (t.vehicle, t.part))
                    .collect(),
                group: aim.group,
                lines: aim.lines,
            }),
            route: status
                .route
                .as_ref()
                .map(|r| (r.target, r.steps.clone(), r.moving)),
            window_route: status.window_route,
            guide_exit: game.guide_exit,
            guide_stair: game.guide_stair,
            overmap_waypoint: game.overmap_waypoint,
            overmap_player: game.overmap_player(),
            map_notes: game.map_notes.clone(),
            autodrive_mark: panels::autodrive_mark(game),
        }
    }
}

pub(crate) use super::crafting::browser::RecipeFreshCache;

/// Cached world-derived projection shared across menu cursor steps when
/// nothing in the simulation or camera marks changed.
pub(crate) struct CachedWorldView {
    key: WorldViewKey,
    base_marks_len: usize,
    prepared_marks: Vec<super::marks::Mark>,
    edge_highlights: Vec<super::marks::Mark>,
    scene: Scene,
    spectator_scene: Option<Box<Scene>>,
    nearby: Vec<NearbyEntity>,
    /// Full untruncated nearby list so cache-hit `suggested_actions` matches cache misses.
    nearby_all: Vec<NearbyEntity>,
    overmap_mini: Option<OvermapMini>,
    heard: Heard,
    flames: Option<String>,
    healing: Option<String>,
    blast_toll: Option<String>,
    trap: Option<String>,
    vehicle: Option<String>,
    grabbed: Option<String>,
    injuries_alert: Option<String>,
    aim: Option<AimInfo>,
    guide: Option<String>,
    visuals: bool,
    log_now: Option<u64>,
}

pub(crate) fn fire_mode_label(language: Language, mode: &str) -> &str {
    if language.korean() {
        match mode {
            "DEFAULT" => "단발",
            "AUTO" => "연사",
            "BURST" | "burst" => "점사",
            "DOUBLE" => "2연발",
            "MULTI" => "다연발",
            _ => mode,
        }
    } else {
        mode
    }
}

fn aim_line_blocked(preview: Option<&Result<crt_core::RangedPreview, crt_core::Outcome>>) -> bool {
    matches!(
        preview,
        Some(
            Err(crt_core::Outcome::Blocked)
                | Ok(crt_core::RangedPreview {
                    blocked_at: Some(_),
                    ..
                })
        )
    )
}

fn format_injury_alert(
    language: Language,
    bleed: u32,
    bites: u8,
    fractures: u8,
    infected: u8,
) -> Option<String> {
    let tr = |ko, en| language.text(ko, en);
    let mut parts = Vec::new();
    for (label, count) in [
        (tr("출혈", "Bleed"), bleed),
        (tr("물림", "Bite"), u32::from(bites)),
        (tr("골절", "Break"), u32::from(fractures)),
        (tr("감염", "Inf"), u32::from(infected)),
    ] {
        if count > 0 {
            parts.push(format!("{label} {count}"));
        }
    }
    (!parts.is_empty()).then(|| parts.join("  "))
}

#[cfg(test)]
mod aim_tests {
    use super::*;

    /// What: the web sidebar `injuries_alert` pill shows only active wound
    /// conditions (bleed/bite/break/infection) without repeating Pain, Speed,
    /// limb HP, or `# <weather>`. Why: #338 embedded the terminal status line
    /// and weather hint inside the yellow alert box. How: call
    /// `format_injury_alert` directly for empty and active wound states.
    #[test]
    fn injury_alert_contains_only_active_wound_conditions() {
        assert_eq!(format_injury_alert(Language::Ko, 0, 0, 0, 0), None);
        assert_eq!(
            format_injury_alert(Language::Ko, 0, 0, 0, 1).as_deref(),
            Some("감염 1")
        );
        assert_eq!(
            format_injury_alert(Language::En, 2, 1, 1, 0).as_deref(),
            Some("Bleed 2  Bite 1  Break 1")
        );
    }

    /// What: `Line blocked` triggers only for real obstructions (`Outcome::Blocked`
    /// or `blocked_at`), not missing magazine/ammo errors, and KO localizes
    /// `DEFAULT` fire mode as `단발`. Why: #287 reported `Line blocked` on an
    /// unloaded Glock 19 over an open lane and untranslated `DEFAULT` in KO.
    /// How: call `aim_line_blocked` and `fire_mode_label` directly across variants.
    #[test]
    fn aim_blocked_only_for_obstructions_and_localizes_default_mode() {
        assert!(!aim_line_blocked(None));
        assert!(!aim_line_blocked(Some(&Err(crt_core::Outcome::NoMagazine))));
        assert!(!aim_line_blocked(Some(&Err(crt_core::Outcome::NoAmmo))));
        assert!(aim_line_blocked(Some(&Err(crt_core::Outcome::Blocked))));
        let clear = crt_core::RangedPreview {
            range: 10,
            distance: 5,
            dispersion: 0,
            move_cost: 100,
            aim_cost: 0,
            blocked_at: None,
            cover_at: None,
            shots: 1,
            burst_penalty: 0,
        };
        assert!(!aim_line_blocked(Some(&Ok(clear))));
        let hit = crt_core::RangedPreview {
            blocked_at: Some(crt_core::Point { x: 3, y: 3 }),
            ..clear
        };
        assert!(aim_line_blocked(Some(&Ok(hit))));
        assert_eq!(fire_mode_label(Language::Ko, "DEFAULT"), "단발");
        assert_eq!(fire_mode_label(Language::En, "DEFAULT"), "DEFAULT");
        assert_eq!(fire_mode_label(Language::Ko, "AUTO"), "연사");
        assert_eq!(fire_mode_label(Language::En, "AUTO"), "AUTO");
        assert_eq!(fire_mode_label(Language::Ko, "BURST"), "점사");
        assert_eq!(fire_mode_label(Language::Ko, "burst"), "점사");
        assert_eq!(fire_mode_label(Language::Ko, "DOUBLE"), "2연발");
        assert_eq!(fire_mode_label(Language::Ko, "MULTI"), "다연발");
    }
}
