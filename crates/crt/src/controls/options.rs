//! BN's options window, for the settings that the game itself keeps: they
//! change play or the text of the game, so they belong to the save and work
//! in the terminal and in the browser. What belongs to one screen, such as
//! the tileset, stays with that screen. A setting without an effect in CRT is
//! not listed.

use anyhow::{bail, ensure, Context, Result};
use crt_core::{character::SkillRust, gates, SoundLevel, WorldSetting};
use serde::{Deserialize, Serialize};

use super::{
    panels::{Deed, PanelDef, Step, SELECT},
    PanelMenu, Session,
};
use crate::view::{
    panels::{ListPanel, PanelRow},
    Language,
};

/// `options_manager::show` with one tab for each page.
pub(crate) const PANEL: PanelDef = PanelDef {
    id: "options",
    key: None,
    label: ("설정", "Options"),
    available: |game| {
        let mission = &game.mission;
        mission.asks_at_pickup()
            && mission.world.in_wave(gates::UI_WORLD_OPTIONS)
            && !mission.phase.finished()
    },
    open: |_| Step::Free,
    content,
    choose,
};

pub(super) const TABS: [(&str, &str); 3] = [
    ("일반 설정", "General"),
    ("현재 월드맵", "Current world"),
    ("디버그", "Debug"),
];

/// SOUND_DISPLAY_TYPE: how the sidebar writes the noise around the survivor.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum SoundDisplay {
    #[default]
    Tiles,
    Decibels,
    RelativeDecibels,
}

impl SoundDisplay {
    pub(crate) fn is_default(&self) -> bool {
        *self == Self::default()
    }

    pub(crate) fn value(self, sound: SoundLevel) -> i32 {
        match self {
            Self::Tiles => sound.tiles() as i32,
            Self::Decibels => sound.decibels,
            Self::RelativeDecibels => sound.relative(),
        }
    }

    fn next(self) -> Self {
        match self {
            Self::Tiles => Self::Decibels,
            Self::Decibels => Self::RelativeDecibels,
            Self::RelativeDecibels => Self::Tiles,
        }
    }
}

/// One line of the window. The number of a row is its place in this list.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Setting {
    AutoPickup,
    SafeMode,
    AutoNotes,
    NoteStairs,
    NoteExtras,
    NoteFavorites,
    Sound,
    World(WorldSetting),
    Rust,
}

const SETTINGS: [Setting; 11] = [
    Setting::AutoPickup,
    Setting::SafeMode,
    Setting::AutoNotes,
    Setting::NoteStairs,
    Setting::NoteExtras,
    Setting::NoteFavorites,
    Setting::Sound,
    Setting::World(WorldSetting::Rot),
    Setting::World(WorldSetting::Construction),
    Setting::World(WorldSetting::Crafting),
    Setting::Rust,
];

const RUST: [SkillRust; 5] = [
    SkillRust::Vanilla,
    SkillRust::Capped,
    SkillRust::Int,
    SkillRust::IntCap,
    SkillRust::Off,
];

/// The field for a number, and the most bytes in it.
const FIELD: &str = "option";
const DIGITS: usize = 6;

impl Setting {
    fn tab(self) -> usize {
        match self {
            Self::World(_) => 1,
            Self::Rust => 2,
            _ => 0,
        }
    }

    /// Whether the setting does something in this game.
    fn works(self, game: &Session) -> bool {
        let world = &game.mission.world;
        match self {
            Self::AutoPickup => (super::pickup_rules::PANEL.available)(game),
            Self::SafeMode => world.in_wave(gates::UI_SAFE_MODE),
            Self::AutoNotes | Self::NoteStairs | Self::NoteExtras | Self::NoteFavorites => {
                game.mission.scenario_world()
            }
            Self::Sound => world.senses_enabled(),
            Self::World(_) => true,
            Self::Rust => world.in_wave(gates::SM_EXERCISE) && world.training().is_some(),
        }
    }

    /// The name and the help of BN.
    fn words(self) -> [(&'static str, &'static str); 2] {
        match self {
            Self::AutoPickup => [
                ("자동 줍기 켜기", "Auto pickup enabled"),
                (
                    "물품 자동 줍기를 활성화합니다. 자동줍기 관리자에서 줍기 규칙을 설정할 수 있습니다.",
                    "Enable item auto pickup.  Change pickup rules with the Auto Pickup Manager.",
                ),
            ],
            Self::SafeMode => [
                ("안전모드", "Safe mode"),
                (
                    "켜면, 적대적인 괴물/NPC가 접근시 경고합니다.",
                    "If true, will hold the game and display a warning if a hostile monster/npc is approaching.",
                ),
            ],
            Self::AutoNotes => [
                ("자동 메모", "Auto notes"),
                (
                    "설정을 켜면, 자동으로 지도에 메모를 남깁니다.",
                    "If true, automatically sets notes",
                ),
            ],
            Self::NoteStairs => [
                ("자동 메모 (계단)", "Auto notes (stairs)"),
                (
                    "이 설정을 켜면, 계단이 있는 장소에 자동으로 메모를 남깁니다.",
                    "If true, automatically sets notes on places that have stairs that go up or down",
                ),
            ],
            Self::NoteExtras => [
                ("자동 메모 (특이한 지역)", "Auto notes (map extras)"),
                (
                    "설정을 켜면, 자동으로 다양한 특이 지역에 메모를 남깁니다.",
                    "If true, automatically sets notes on places that contain various map extras",
                ),
            ],
            Self::NoteFavorites => [
                (
                    "자동 메모 (즐겨찾기된 물품 떨어뜨림)",
                    "Auto notes (dropped favorites)",
                ),
                (
                    "설정을 켜면, 즐겨찾기된 물품을 떨어뜨린 곳에 자동적으로 메모를 남깁니다.",
                    "If true, automatically sets notes when player drops favorited items.",
                ),
            ],
            Self::Sound => [
                ("소리 표시 종류", "Sound Display Type"),
                (
                    "데시벨, 상대 데시벨, 대략적 타일 거리 중 전환합니다.",
                    "Switch between decibels, relative decibels, and rough tile distance.",
                ),
            ],
            Self::World(WorldSetting::Rot) => [
                ("음식 부패 속도 계수", "Food spoilage rate scaling factor"),
                (
                    "음식과 시체가 얼마나 빨리 썩는지 결정하는 계수입니다. 숫자가 높아지면 부패가 더 빨라집니다. 0.00으로 설정하면 부패가 비활성화됩니다.",
                    "A scaling factor that determines how fast food and corpses spoil.  A higher number means faster spoilage.  Set to 0.00 to stop spoilage.",
                ),
            ],
            Self::World(WorldSetting::Construction) => [
                ("건설 속도 백분율", "Construction speed percentage"),
                (
                    "건설에 걸리는 시간을 백분율로 조정합니다. 50은 두 배 빠르고 200은 두 배 오래 걸립니다. 0으로 설정하면 건설이 즉시 완료됩니다.",
                    "Sets the time of construction in percents.  '50' is two times faster than default, '200' is two times longer.  '0' makes construction instant.",
                ),
            ],
            Self::World(WorldSetting::Crafting) => [
                ("제작 속도 백분율", "Crafting speed percentage"),
                (
                    "물품 제작에 걸리는 시간을 백분율로 조정합니다. 50은 소요 시간을 50%로, 200은 소요 시간을 200%로 설정합니다. 0으로 설정하면 제작이 즉시 완료됩니다.",
                    "Sets default crafting speed in percents.  '50' is two times faster than default, '200' is two times longer.  '0' makes crafting instant.",
                ),
            ],
            Self::Rust => [
                ("기술 망각", "Skill rust"),
                (
                    "기술 감쇄 수준 설정. 바닐라: 카타클리즘 기본 - 제한: 기술 수준 2를 최대치로 제한 - 지능: 지능에 따라 변경 - 지능제한: 지능에 따라 변경하며, 최대치를 제한 - 끄기: 기술 감쇄를 제거.",
                    "Set the level of skill rust.  Vanilla: Vanilla Cataclysm - Capped: Capped at skill levels 2 - Int: Intelligence dependent - IntCap: Intelligence dependent, capped - Off: None at all.",
                ),
            ],
        }
    }

    fn switched(self, game: &Session) -> Option<bool> {
        let notes = &game.scenario_controls.auto_notes;
        Some(match self {
            Self::AutoPickup => game.mission.world.auto_pickup_enabled(),
            Self::SafeMode => game.safe_mode.enabled,
            Self::AutoNotes => !notes.off,
            Self::NoteStairs => notes.stairs,
            Self::NoteExtras => !notes.no_extras,
            Self::NoteFavorites => !notes.no_favorites,
            _ => return None,
        })
    }

    /// The value as BN writes it, or None where it cannot change now.
    fn value(self, game: &Session, language: Language) -> Option<String> {
        let world = &game.mission.world;
        let (ko, en) = match self {
            Self::Sound => match game.scenario_controls.sound_display {
                SoundDisplay::Tiles => ("대략적 타일 거리", "Rough Tiles"),
                SoundDisplay::Decibels => ("데시벨", "Decibels"),
                SoundDisplay::RelativeDecibels => ("상대 데시벨", "Relative Decibels"),
            },
            Self::World(setting) => {
                let value = world.world_setting(setting)?;
                return Some(number(setting, value));
            }
            Self::Rust => match world.skill_rust_mode() {
                SkillRust::Vanilla => ("바닐라", "Vanilla"),
                SkillRust::Capped => ("제한", "Capped"),
                SkillRust::Int => ("지능", "Int"),
                SkillRust::IntCap => ("지능+제한", "IntCap"),
                SkillRust::Off => ("끄기", "Off"),
            },
            _ => {
                if self.switched(game)? {
                    ("켬", "True")
                } else {
                    ("끔", "False")
                }
            }
        };
        Some(language.text(ko, en).into())
    }
}

fn number(setting: WorldSetting, value: u16) -> String {
    match setting {
        WorldSetting::Rot => format!("{:.2}", f64::from(value) / 100.),
        WorldSetting::Construction | WorldSetting::Crafting => format!("{value}%"),
    }
}

/// The largest value of an option, as BN limits it.
fn limit(setting: WorldSetting) -> u16 {
    match setting {
        WorldSetting::Rot => 10_000,
        WorldSetting::Construction | WorldSetting::Crafting => 1000,
    }
}

/// Read a typed value. Like the text field of BN, take what is not a number
/// as no answer and hold the rest within the limits.
fn read(setting: WorldSetting, text: &str) -> Option<u16> {
    let typed: f64 = text.trim().trim_end_matches('%').trim_end().parse().ok()?;
    let scale = if setting == WorldSetting::Rot {
        100.
    } else {
        1.
    };
    typed
        .is_finite()
        .then(|| (typed * scale).round().clamp(0., f64::from(limit(setting))) as u16)
}

fn content(game: &Session, menu: &PanelMenu, language: Language) -> ListPanel {
    let tab = menu.tab.unwrap_or(0);
    let mut list = ListPanel::new(PANEL.id, "");
    list.show_tabs(&TABS, tab, language);
    for (id, setting) in (1..).zip(SETTINGS) {
        if setting.tab() != tab || !setting.works(game) {
            continue;
        }
        let [name, help] = setting.words().map(|(ko, en)| language.text(ko, en));
        let value = setting.value(game, language);
        let mut row = PanelRow::new(id, [name.to_owned(), value.clone().unwrap_or_default()]);
        row.detail = help.into();
        if value.is_none() {
            row.enabled = false;
            row.detail = language
                .text(
                    "하던 건설을 마치거나 그만둔 뒤에 바꿀 수 있습니다.",
                    "Finish or give up the building in progress before you change this.",
                )
                .into();
        }
        list.rows.push(row);
    }
    list.empty = Some(
        language
            .text(
                "이 게임에서 효과가 있는 설정이 없습니다.",
                "No option of this page has an effect in this game.",
            )
            .into(),
    );
    list.action('.', language.text("값 바꾸기", "Change value"));
    list
}

fn choose(game: &mut Session, row: u64, deed: &Deed) -> Result<Step> {
    let setting = usize::try_from(row)
        .ok()
        .and_then(|row| SETTINGS.get(row.checked_sub(1)?))
        .copied()
        .context("no such option")?;
    ensure!(setting.works(game), "this option has no effect here");
    if let (Setting::World(option), Deed::Text { field, text }) = (setting, deed) {
        ensure!(field == FIELD, "no such field");
        let Some(value) = read(option, text) else {
            return Ok(Step::Free);
        };
        let world = &mut game.mission.world;
        if world.world_setting(option) == Some(value) {
            return Ok(Step::Free);
        }
        world.set_world_setting(option, value)?;
        return Ok(Step::Changed);
    }
    ensure!(matches!(deed, Deed::Act('.' | SELECT)), "no such action");
    let on = setting.switched(game);
    let world = &mut game.mission.world;
    let controls = &mut game.scenario_controls;
    let notes = &mut controls.auto_notes;
    match setting {
        Setting::AutoPickup => world.set_auto_pickup_enabled(on == Some(false))?,
        Setting::SafeMode => return Ok(crate::safe_mode::toggle(game)),
        Setting::AutoNotes => notes.off = !notes.off,
        Setting::NoteStairs => notes.stairs = !notes.stairs,
        Setting::NoteExtras => notes.no_extras = !notes.no_extras,
        Setting::NoteFavorites => notes.no_favorites = !notes.no_favorites,
        Setting::Sound => controls.sound_display = controls.sound_display.next(),
        Setting::Rust => {
            let now = RUST
                .iter()
                .position(|mode| *mode == world.skill_rust_mode())
                .context("unknown skill rust")?;
            world.change_skill_rust(RUST[(now + 1) % RUST.len()])?;
        }
        Setting::World(option) => {
            let Some(value) = world.world_setting(option) else {
                bail!("a building in progress needs its duration");
            };
            return Ok(Step::Text {
                field: FIELD,
                label: setting.words()[0],
                text: number(option, value).trim_end_matches('%').into(),
                limit: DIGITS,
            });
        }
    }
    Ok(Step::Changed)
}
