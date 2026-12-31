//! The notes that BN writes on the overmap by itself (`auto_note.cpp`): at a
//! map extra, at stairs that the survivor used and at a dropped favourite.
//!
//! The text of such a note is English in the save, as the data has it. A
//! screen translates it, until the player writes a text of their own.
use std::collections::{BTreeMap, BTreeSet};

use crt_core::gates;
use serde::{Deserialize, Serialize};

use super::MapNotes;
use crate::{controls::Session, mission::Mission, view::Language};

/// The options on BN's General page. The defaults of BN are not written.
#[derive(Clone, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub(crate) struct AutoNotes {
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub off: bool,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub stairs: bool,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub no_extras: bool,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub no_favorites: bool,
    /// Map extras that the player switched in the manager.
    #[serde(skip_serializing_if = "BTreeSet::is_empty")]
    pub switched: BTreeSet<String>,
}

impl AutoNotes {
    pub(crate) fn is_default(&self) -> bool {
        *self == Self::default()
    }

    /// Whether BN makes a note at this kind of map extra.
    pub(crate) fn notes_extra(&self, mission: &Mission, id: &str) -> bool {
        let label = mission.world.map().catalog().extra_label(id);
        label.is_some_and(|label| label.autonote) != self.switched.contains(id)
    }
}

/// What the next action is compared with. It follows from the state of the
/// game, so no save needs it.
#[derive(Clone, Debug, Default)]
pub(crate) struct NoteWatch {
    floor: i32,
    /// The favourites of this area and the overmap tile of each that nobody carries.
    favorites: BTreeMap<u64, Option<[i32; 3]>>,
}

/// The floors of the overmap that BN looks at around used stairs.
const REVEAL_RADIUS: i32 = 40;
const DOWN: &str = "AUTO: goes down";
const UP: &str = "AUTO: goes up";

/// `get_note_string_from_color` for the short codes that a note accepts.
fn color_code(color: &str) -> &'static str {
    match color.trim_start_matches("c_") {
        "brown" => "br",
        "light_gray" => "lg",
        "dark_gray" => "dg",
        "light_red" => "r",
        "red" => "R",
        "light_green" => "g",
        "green" => "G",
        "light_blue" => "b",
        "blue" => "B",
        "white" => "W",
        "cyan" => "C",
        "light_cyan" => "c",
        "pink" => "P",
        "magenta" => "m",
        _ => "y",
    }
}

/// The words of an automatic note in the language of the screen.
pub(super) fn words(text: &str, language: Language) -> String {
    let part = |part: &str| match part {
        DOWN => language.text("자동: 내려가기", DOWN).into(),
        UP => language.text("자동: 올라가기", UP).into(),
        _ => match part.split_once(": ") {
            Some((name, about)) => {
                format!(
                    "{}: {}",
                    language.map_extra(name),
                    language.map_extra(about)
                )
            }
            None if language.korean() => Language::korean_names(part),
            None => part.to_owned(),
        },
    };
    text.split("; ").map(part).collect::<Vec<_>>().join("; ")
}

/// Whether this game writes notes by itself.
fn active(game: &Session) -> bool {
    game.mission.scenario_world()
        && game.mission.world.in_wave(gates::UI_WORLD_OPTIONS)
        && !game.scenario_controls.auto_notes.off
}

/// The map extra where this game began, if its kind has a name in BN. Other
/// places of a new world have no map extras in CRT.
pub(crate) fn discovered<'a>(mission: &'a Mission) -> Option<(&'a str, [i32; 3])> {
    let (id, at) = mission.world.scenario_extra()?;
    let label = mission.world.map().catalog().extra_label(id)?;
    (!label.name.is_empty()).then_some((id, at))
}

impl MapNotes {
    /// An automatic note never takes the place of another note.
    fn write_auto(&mut self, at: [i32; 3], text: String) {
        // At the limit of the list the player loses nothing that they wrote.
        if self.at(at).is_none() && self.write(at, text).is_ok() {
            self.mark_auto(at);
        }
    }

    fn mark_auto(&mut self, at: [i32; 3]) {
        if let Some(note) = self.entries.iter_mut().find(|n| n.position() == at) {
            note.auto = true;
        }
    }

    /// Add the names of dropped favourites to the note of this place.
    fn add_dropped(&mut self, at: [i32; 3], sprite: Option<&str>, names: &[&str]) {
        let names = names.join("; ");
        let Some(note) = self.at(at) else {
            let sprite = sprite.map_or_else(String::new, |id| format!("SPRITE:{id};"));
            return self.write_auto(at, format!("{sprite}{names}"));
        };
        let (auto, text) = (note.auto, format!("{}; {names}", note.text));
        if self.write(at, text).is_ok() && auto {
            self.mark_auto(at);
        }
    }

    /// `maybe_remove_favorite_drop_note`: take one copy of the name of a
    /// favourite that is picked up again out of the note, and remove a purely
    /// automatic note with no danger radius once no names remain.
    fn drop_name(&mut self, at: [i32; 3], name: &str) {
        let Some(note) = self.at(at) else { return };
        let mut parts: Vec<_> = note
            .text
            .split(';')
            .map(str::trim)
            .filter(|part| !part.is_empty())
            .collect();
        let Some(index) = parts.iter().rposition(|part| *part == name) else {
            return;
        };
        parts.remove(index);
        let (auto, danger) = (note.auto, note.danger_radius);
        if parts.iter().all(|part| part.starts_with("SPRITE:")) && danger.is_none() {
            self.remove_at(at);
        } else if self.write(at, parts.join("; ")).is_ok() && auto {
            self.mark_auto(at);
        }
    }
}

impl NoteWatch {
    pub(crate) fn new(mission: &Mission) -> Self {
        if !mission.scenario_world() || !mission.world.in_wave(gates::UI_WORLD_OPTIONS) {
            return Self::default();
        }
        let world = &mission.world;
        let floor = i32::from(world.elevation());
        let favorites = world
            .favorite_items()
            .into_iter()
            .map(|(id, point)| {
                let at = point.map(|p| {
                    let [x, y] = world.atlas_tile(p);
                    [x, y, floor]
                });
                (id, at)
            })
            .collect();
        Self { floor, favorites }
    }
}

impl Session<'_> {
    /// The first note of a new game, at the crash or the camp where it began.
    pub(crate) fn note_start(&mut self) {
        let game = &self.mission;
        if !active(self) || game.world.elapsed_moves() != 0 {
            return;
        }
        let Some((id, at)) = discovered(game) else {
            return;
        };
        let controls = &self.scenario_controls.auto_notes;
        if controls.no_extras || !controls.notes_extra(game, id) {
            return;
        }
        let Some(label) = game.world.map().catalog().extra_label(id) else {
            return;
        };
        let sprite = label
            .sprite
            .as_ref()
            .map_or_else(String::new, |id| format!("SPRITE:{id};"));
        let text = format!(
            "{sprite}{}:{};{}: {}",
            label.symbol.unwrap_or('N'),
            color_code(&label.color),
            label.name,
            label.description
        );
        self.map_notes.write_auto(at, text);
    }

    /// Write the notes that the last action gives. Called once for each
    /// recorded action.
    pub(crate) fn write_auto_notes(&mut self) {
        let next = NoteWatch::new(&self.mission);
        let last = std::mem::replace(&mut self.note_watch, next);
        if !active(self) || self.mission.phase.finished() {
            return;
        }
        if self.scenario_controls.auto_notes.stairs && last.floor != self.note_watch.floor {
            self.note_stairs(last.floor, self.note_watch.floor);
        }
        if !self.scenario_controls.auto_notes.no_favorites {
            self.note_favorites(&last);
        }
    }

    fn note_favorites(&mut self, last: &NoteWatch) {
        let world = &self.mission.world;
        let name = |id: u64| {
            let kind = world.instance(id)?.kind;
            Some((world.item_id(kind), Language::En.item_name_of(world, kind)))
        };
        let mut dropped: BTreeMap<[i32; 3], Vec<(&str, &str)>> = BTreeMap::new();
        let mut taken = Vec::new();
        for (&id, &now) in &self.note_watch.favorites {
            match (last.favorites.get(&id), now) {
                (Some(None), Some(at)) => {
                    if let Some(entry) = name(id) {
                        dropped.entry(at).or_default().push(entry);
                    }
                }
                (Some(Some(at)), None) => {
                    if let Some((_, item_name)) = name(id) {
                        taken.push((*at, item_name));
                    }
                }
                _ => {}
            }
        }
        for (at, item_name) in taken {
            self.map_notes.drop_name(at, item_name);
        }
        for (at, items) in dropped {
            if let Some(&(sprite, _)) = items.first() {
                let alone = (items.len() == 1).then_some(sprite);
                let names: Vec<_> = items.iter().map(|(_, item_name)| *item_name).collect();
                self.map_notes.add_dropped(at, alone, &names);
            }
        }
    }

    /// `game::vertical_notes`: mark on the new floor where known stairs of the
    /// floor before arrive, unless the terrain there shows stairs anyway.
    pub(crate) fn note_stairs(&mut self, before: i32, after: i32) {
        let [px, py, _] = self.overmap_player();
        let world = &self.mission.world;
        let data = world.map().catalog();
        let up = after > before;
        let stairs = |at: [i32; 3]| {
            world
                .scenario_terrain(at)
                .map_or([false; 2], |id| data.overmap_stairs(id))
        };
        let mut found = Vec::new();
        for y in py - REVEAL_RADIUS..=py + REVEAL_RADIUS {
            for x in px - REVEAL_RADIUS..=px + REVEAL_RADIUS {
                let [leads_up, leads_down] = stairs([x, y, before]);
                let [shows_up, shows_down] = stairs([x, y, after]);
                let new = if up {
                    leads_up && !shows_down
                } else {
                    leads_down && !shows_up
                };
                if new && world.remembered_overmap_tile([x, y, before]) {
                    found.push([x, y, after]);
                }
            }
        }
        let text = if up {
            format!(">:W;{DOWN}")
        } else {
            format!("<:W;{UP}")
        };
        for at in found {
            self.map_notes.write_auto(at, text.clone());
        }
    }
}
