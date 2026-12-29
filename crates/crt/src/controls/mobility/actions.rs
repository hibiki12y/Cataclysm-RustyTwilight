//! Everything that the survivor can do with the animals and robots beside
//! them, in one list like BN's pet_menu. A feature describes its action with
//! an [`AnimalAction`] in its own file and adds one entry to `ACTIONS` in
//! `companions.rs`. Rows, the check of a choice, the record in the history and
//! the saved cursor come from here. The keys of the movement menu stay.
pub(super) mod pets;
pub(super) mod robots;

use anyhow::{bail, ensure, Context, Result};
use crt_core::{Direction, Monster, Point, World};

use super::companions::ACTIONS;
use crate::{
    controls::{
        panels::{Deed, PanelDef, PanelMenu, Step},
        Session,
    },
    messages::Message,
    mission::Mission,
    translate::Tongue,
    view::{
        marks::Tone,
        names::said_languages,
        panels::{ListPanel, PanelRow},
        Language,
    },
};

/// Opens from F1, a button or by its id, whenever an animal or a robot that
/// has an action stands beside the survivor.
pub(crate) const PANEL: PanelDef = PanelDef {
    id: "animals",
    key: None,
    label: ("반려동물·로봇", "Pets and robots"),
    available: |game| {
        let world = &game.mission.world;
        !game.mission.phase.finished()
            && world.mobility_enabled()
            && world.boarded_vehicle().is_none()
            && rows(&game.mission, Language::default(), active_slot(game))
                .next()
                .is_some()
    },
    open: |_| Step::Free,
    content,
    choose,
};

type Answer = fn(&mut Session, Target, &Deed) -> Result<Step>;

/// One action of the list.
pub(crate) struct AnimalAction {
    /// Part of each row id, so of the history and of saves. Never change a
    /// number and never give it to another action.
    pub id: u8,
    /// The rows for one creature: none when the action has no meaning for it,
    /// one for each item that the player can choose, or a blocked one.
    pub entries: fn(&Site) -> Vec<Entry>,
    /// Do it. `World` checks the rules, and a refusal changes nothing.
    pub run: fn(&mut Session, Target) -> Result<Step>,
    /// Takes the text or the square that `run` asked for.
    pub answer: Option<Answer>,
}

/// One creature beside the survivor, as an action sees it.
pub(crate) struct Site<'g, 'a> {
    pub game: &'g Mission<'a>,
    pub creature: &'g Monster<'a>,
    pub dir: Direction,
    pub language: Language,
}

/// What a chosen row stands for.
#[derive(Clone, Copy)]
pub(crate) struct Target {
    pub dir: Direction,
    pub arg: u64,
}

pub(crate) struct Entry {
    /// Which of the rows of this action it is: a physical item id or a
    /// number of the action's own, never a position in the list.
    arg: u64,
    label: String,
    detail: String,
    enabled: bool,
    /// Only Y confirms it.
    danger: bool,
}

impl Entry {
    pub fn new(arg: u64, label: impl Into<String>, detail: impl Into<String>) -> Self {
        Self {
            arg,
            label: label.into(),
            detail: detail.into(),
            enabled: true,
            danger: false,
        }
    }

    pub fn dangerous(mut self) -> Self {
        self.danger = true;
        self
    }

    /// Shown with the reason, but it cannot be chosen.
    pub fn blocked(label: impl Into<String>, reason: impl Into<String>) -> Self {
        Self {
            enabled: false,
            ..Self::new(0, label, reason)
        }
    }
}

impl<'g, 'a> Site<'g, 'a> {
    pub fn world(&self) -> &'g World<'a> {
        &self.game.world
    }

    pub fn tr<'t>(&self, ko: &'t str, en: &'t str) -> &'t str {
        self.language.text(ko, en)
    }

    pub fn item(&self, id: u64) -> String {
        self.language.item_label(self.game, id)
    }

    pub fn kind(&self, id: &str) -> String {
        self.language.kind_label(self.game, id)
    }

    pub fn moves(&self, moves: u32) -> String {
        match moves {
            0 => self
                .tr("행동력을 쓰지 않습니다.", "It takes no time.")
                .into(),
            _ => format!("{moves}{}", self.tr(" 행동력.", " moves.")),
        }
    }
}

struct Choice {
    row: u64,
    action: &'static AnimalAction,
    target: Target,
    creature: String,
    entry: Entry,
}

/// A replay has no open panel. Its row already identifies the physical creature.
fn active_slot(game: &Session) -> Option<usize> {
    game.panel().and_then(|menu| menu.animal_slot)
}

impl PanelMenu {
    pub(in crate::controls) fn valid_animal(&self, game: &Session) -> bool {
        let Some(slot) = self.animal_slot else {
            return true;
        };
        self.id == PANEL.id
            && self.cursor.is_none()
            && self.pages.is_empty()
            && rows(&game.mission, Language::default(), Some(slot))
                .any(|choice| self.row.map_or(true, |row| row == 0 || row == choice.row))
    }
}

/// BN names the creature even if it has no menu and examination continues on the tile.
pub(in crate::controls) fn description(world: &World, creature: &Monster) -> Message {
    let [ko, en] = said_languages().map(|lang| {
        let species = lang.creature_name(world, creature);
        match world.pet_display_name(creature) {
            Some(name) => format!("{species}: {name}"),
            None => species.to_owned(),
        }
    });
    let charge = world
        .mech_status(creature)
        .and_then(|mech| (100 * u64::from(mech.charges?)).checked_div(u64::from(mech.capacity)));
    match charge {
        Some(percent) => Message::new(
            Tone::Plain,
            &format!("{ko}이(가) 있습니다.  배터리 잔량은 {percent}%입니다."),
            &format!("There is a {en}.  Battery level: {percent}%"),
        ),
        None => Message::new(
            Tone::Plain,
            &format!("{ko}이(가) 있습니다."),
            &format!("There is a {en}."),
        ),
    }
}

impl Session<'_> {
    /// Only a menu consumes the examine request. Opening it clears old notices.
    pub(in crate::controls) fn examine_monster(&mut self, at: Point) -> Result<bool> {
        let world = &self.mission.world;
        let Some(creature) = world
            .monsters()
            .iter()
            .find(|m| m.hp > 0 && m.position == at && world.can_see_monster(m))
        else {
            return Ok(false);
        };
        let message = description(world, creature);
        let slot = creature.slot();
        let first = if world.mobility_enabled() && world.boarded_vehicle().is_none() {
            rows(&self.mission, Language::default(), Some(slot))
                .next()
                .map(|choice| choice.row)
        } else {
            None
        };
        if let Some(row) = first {
            self.open_panel(PANEL.id)?;
            self.panel.animal_slot = Some(slot);
            self.panel.row = Some(row);
        }
        self.observe_message(message);
        Ok(first.is_some())
    }
}

/// A list never shows a creature that the survivor does not see.
fn sites<'g, 'a>(
    game: &'g Mission<'a>,
    language: Language,
) -> impl Iterator<Item = Site<'g, 'a>> + 'g {
    let world = &game.world;
    Direction::ALL.into_iter().filter_map(move |dir| {
        let at = world.player().neighbor(dir)?;
        let creature = world
            .monsters()
            .iter()
            .find(|m| m.hp > 0 && m.position == at)?;
        world.can_see_monster(creature).then_some(Site {
            game,
            creature,
            dir,
            language,
        })
    })
}

fn rows<'g>(
    game: &'g Mission,
    language: Language,
    slot: Option<usize>,
) -> impl Iterator<Item = Choice> + 'g {
    let sites =
        sites(game, language).filter(move |site| slot.map_or(true, |s| site.creature.slot() == s));
    sites.flat_map(|site| {
        let creature = site
            .language
            .creature_label(site.game, site.creature, site.dir);
        let choices: Vec<_> = ACTIONS
            .iter()
            .flat_map(|&action| {
                let entries = (action.entries)(&site).into_iter();
                entries.map(move |entry| (action, entry))
            })
            .map(|(action, entry)| Choice {
                row: row_id(site.creature.slot(), action.id, entry.arg),
                action,
                target: Target {
                    dir: site.dir,
                    arg: entry.arg,
                },
                creature: creature.clone(),
                entry,
            })
            .collect();
        choices
    })
}

/// One number for the creature, the action and the item. A late choice can
/// so never reach another animal that has moved to the same square. The three
/// need more bits than a number in JSON can hold, so this is a hash (FNV-1a)
/// of 53 bits. The history contains it: it may never change.
fn row_id(slot: usize, action: u8, arg: u64) -> u64 {
    let hash = digest(
        (slot as u64)
            .to_le_bytes()
            .into_iter()
            .chain([action])
            .chain(arg.to_le_bytes()),
    );
    // Row 0 stands for the whole list.
    (hash >> 11).max(1)
}

/// A number for something that has a name instead of an id, such as a kind of
/// ammunition.
pub(crate) fn name_arg(names: &[&str]) -> u64 {
    digest(names.iter().flat_map(|name| name.bytes().chain([0])))
}

fn digest(bytes: impl IntoIterator<Item = u8>) -> u64 {
    bytes.into_iter().fold(0xcbf2_9ce4_8422_2325, |hash, byte| {
        (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3)
    })
}

fn content(game: &Session, menu: &PanelMenu, language: Language) -> ListPanel {
    let (ko, en) = PANEL.label;
    let mut list = ListPanel::new(PANEL.id, language.text(ko, en));
    list.rows = rows(&game.mission, language, menu.animal_slot)
        .map(|choice| {
            let mut row = PanelRow::new(choice.row, [choice.creature, choice.entry.label]);
            row.detail = choice.entry.detail;
            row.enabled = choice.entry.enabled;
            row.danger = choice.entry.danger;
            row
        })
        .collect();
    list.action('.', language.text("실행", "Do it"));
    list
}

fn choose(game: &mut Session, row: u64, deed: &Deed) -> Result<Step> {
    let choice = rows(&game.mission, Language::default(), active_slot(game))
        .find(|choice| choice.row == row)
        .context("the creature or the action is gone")?;
    ensure!(choice.entry.enabled, "this action is not possible now");
    let Choice {
        action,
        target,
        entry,
        ..
    } = choice;
    match deed {
        Deed::Act('.') => (action.run)(game, target),
        // The shared panel code refuses `.` for a dangerous row.
        Deed::Act('y') if entry.danger => (action.run)(game, target),
        Deed::Act(_) => bail!("no such action"),
        answer => action.answer.context("this action asks for nothing")?(game, target, answer),
    }
}

/// Tell the result in both languages. The step to return after a change.
pub(crate) fn done(
    game: &mut Session,
    tone: Tone,
    text: impl Fn(&Mission, Language) -> String,
) -> Step {
    let [ko, en] = [Tongue::bundled_korean(), Language::En].map(|lang| text(&game.mission, lang));
    game.tell(Message::new(tone, ko.trim(), en.trim()));
    Step::Changed
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The history of a campaign and an open list in a save hold these
    /// numbers. This test fails when someone changes the number of an action
    /// or how a row number is made. Add new actions at the end of the table
    /// here: the order on the screen is free.
    #[test]
    fn recorded_numbers_never_change() {
        let mut ids: Vec<_> = ACTIONS.iter().map(|action| action.id).collect();
        ids.sort_unstable();
        let known: Vec<_> = (1..=22).chain([255]).collect();
        assert_eq!(ids, known);
        assert_eq!(row_id(0, 1, 0), FIRST);
        assert_eq!(row_id(7, 19, u64::MAX), LAST);
        assert_eq!(name_arg(&["9mm", "9mmfmj"]), AMMO);
        assert_ne!(name_arg(&["ab", "c"]), name_arg(&["a", "bc"]));
    }

    const FIRST: u64 = 6_564_079_926_225_812;
    const LAST: u64 = 6_380_972_985_350_619;
    const AMMO: u64 = 18_172_532_758_009_157_856;

    /// Adjacent creatures hidden from sight must not be listed in mobility
    /// animal actions.
    #[test]
    fn sites_excludes_unseen_adjacent_monster() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json");
        let (mut data, maps) = crt_core::Catalog::load_with_maps(&root).unwrap();
        data.enable_implant_rules();
        let data: &'static crt_core::Catalog = Box::leak(Box::new(data));
        let maps: &'static crt_core::MapLibrary = Box::leak(Box::new(maps));
        let temp = std::env::temp_dir().join(format!("crt-blind-actions-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&temp);
        std::fs::create_dir_all(temp.join("maps/0.0.0")).unwrap();
        let raw = serde_json::json!({
            "turn": 43200,
            "player": {
                "name": "Explorer",
                "abs_pos": [4, 4, 0],
                "str_max": 8,
                "dex_max": 8,
                "int_max": 8,
                "per_max": 8,
                "stamina": 8000,
                "my_bionics": [
                    {"id": "bio_power_storage", "powered": false},
                    {"id": "bio_blindfold", "powered": false}
                ],
                "power_level": "90 kJ",
                "max_power_level": "100 kJ"
            },
            "active_monsters": [
                {"typeid": "mon_dog", "pos_abs": [5, 4, 0], "hp": 20, "friendly": -1}
            ]
        });
        std::fs::write(temp.join("test.sav"), format!("# version 30\n{raw}")).unwrap();
        let map =
            serde_json::json!([{"version":30,"coordinates":[0,0,0],"terrain":[["t_floor",144]]}]);
        std::fs::write(temp.join("maps/0.0.0/0.0.0.map"), map.to_string()).unwrap();
        let save = crt_core::BnSave::load_world(&temp.join("test.sav"), data);
        let _ = std::fs::remove_dir_all(&temp);
        let save = save.unwrap();
        let mut mission = crate::mission::Start {
            campaign: true,
            seed: Some(42),
            bn_import: Some(&save),
            ..Default::default()
        }
        .build(data, Some(maps))
        .unwrap();
        let at = mission.world.monsters()[0].position;
        mission.world.set_bionic("bio_blindfold", true).unwrap();
        assert!(!mission.world.can_see(at));
        assert!(sites(&mission, Language::En).next().is_none());
        let mut game = Session::new(mission);
        let before = game.visible_messages().count();
        assert!(!game.examine_monster(at).unwrap());
        assert_eq!(game.visible_messages().count(), before);
        assert!(game.panel().is_none());
    }
}
