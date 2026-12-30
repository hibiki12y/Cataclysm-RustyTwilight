//! When the lessons of the tutorial appear (BN's `tutorial_game::per_turn` and
//! `post_action`, read from the state) and the keys that they name.
use std::collections::BTreeSet;

use crt_core::{gates, Item, Outcome, Point};

use super::{Mode, Session};
use crate::view::{
    tutorial::{self as text, Keys, Lesson},
    Language,
};

/// The keys that close a lesson, as BN's popups take them.
const CLOSE_KEYS: &str = "Space / Enter / Esc";

/// Units of a kind on the floor and on the survivor.
fn units(game: &Session, id: &str) -> u32 {
    let world = &game.mission.world;
    let data = world.map().catalog();
    world
        .instances()
        .filter(|it| data.item_id(it.kind) == id)
        .map(|it| u32::from(it.count))
        .sum()
}

impl Session<'_> {
    /// Look at the game after an action and queue every lesson that is new.
    pub(crate) fn teach(&mut self) {
        if !self.mission.lessons_on() || self.mission.phase.finished() {
            return;
        }
        let found = self.observed();
        let mut fresh = Vec::new();
        let campaign = self.mission.campaign.as_mut().expect("tutorial campaign");
        let seen = &mut campaign.tutorial.as_mut().expect("tutorial").seen;
        for lesson in found {
            if seen.insert(lesson.id.to_owned()) {
                fresh.push(lesson);
            }
        }
        if fresh.is_empty() {
            return;
        }
        let keys = self.lesson_keys();
        for lesson in fresh {
            match lesson.id {
                "GOT_WEAPON" => self.lesson_zombies(&[(0, -4)]),
                "GUN_FIRE" => self.lesson_zombies(&[(0, -6), (2, -5), (-2, -5)]),
                _ => {}
            }
            self.lessons.push_back((lesson, keys.clone()));
        }
    }

    /// Every lesson that fits the state now, seen before or not.
    fn observed(&self) -> Vec<&'static Lesson> {
        let mission = &self.mission;
        let world = &mission.world;
        let data = world.map().catalog();
        let here = world.player();
        let seen = |lesson: &Lesson| {
            mission
                .tutorial()
                .is_some_and(|t| t.seen.contains(lesson.id))
        };
        let mut found = vec![&text::INTRO, &text::MOVE, &text::LOOK];

        if mission.in_basement() && !world.carries_light() {
            found.push(
                if world.instances().any(|it| {
                    it.position.is_none() && data.item_id(it.kind).starts_with("flashlight")
                }) {
                    &text::DARK
                } else {
                    &text::DARK_NO_FLASH
                },
            );
        }
        if world.injuries().is_some_and(|i| i.pain() > 0) {
            found.push(&text::PAIN);
        }
        if world.wielded_ranged().is_some() && world.recoil() > 0 {
            found.push(&text::RECOIL);
        }
        if world.corpses().any(|c| c.position == here) {
            found.push(&text::BUTCHER);
        }
        if world.monsters().iter().any(|m| {
            data.zombie_stats(m.kind)
                .is_some_and(|stats| m.hp < stats.hp)
        }) || world.corpses().next().is_some()
        {
            found.push(&text::HIT_MONSTER);
        }

        for y in here.y.saturating_sub(1)..=here.y + 1 {
            for x in here.x.saturating_sub(1)..=here.x + 1 {
                let at = Point { x, y };
                let Some(cell) = world.map().at(at) else {
                    continue;
                };
                match cell.terrain.id.as_str() {
                    // A door that was opened and then closed again can also
                    // be broken down.
                    "t_door_c" if seen(&text::CLOSE) => found.push(&text::SMASH),
                    "t_door_c" => found.push(&text::OPEN),
                    "t_door_o" => found.push(&text::CLOSE),
                    "t_stairs_down" => found.push(&text::STAIRS),
                    "t_water_sh" => found.push(&text::PICKUP_WATER),
                    _ => {}
                }
                if cell.furniture.is_some_and(|f| f.id == "f_rack")
                    && world.instances().any(|it| it.position == Some(at))
                {
                    found.extend([&text::EXAMINE, &text::INTERACT]);
                }
            }
        }
        if world.instances().any(|it| it.position == Some(here)) {
            found.push(&text::PICKUP);
        }

        // What the survivor now has, apart from the lighter of the start.
        let held: Vec<_> = world
            .instances()
            .filter(|it| it.position.is_none() && data.item_id(it.kind) != "lighter")
            .collect();
        for it in &held {
            let kind: Item = it.kind;
            if world.armor_stats(kind).is_some() {
                found.push(&text::GOT_ARMOR);
            }
            if data.gun_stats(kind).is_some() {
                found.push(&text::GOT_GUN);
            }
            if data.ammo_stats(kind).is_some() {
                found.push(&text::GOT_AMMO);
            }
            if data.food_stats(kind).is_some() {
                found.push(&text::GOT_FOOD);
            }
            if data.item_id(kind) == "machete" {
                found.push(&text::GOT_WEAPON);
            }
            if data
                .definition_for_item(kind)
                .is_some_and(|d| d.kind == "TOOL")
            {
                found.push(&text::GOT_TOOL);
            }
        }
        for id in world.worn_armor_ids() {
            let Some(kind) = world.instance(id).map(|it| it.kind) else {
                continue;
            };
            if world
                .armor_stats(kind)
                .is_some_and(|a| a.coverage >= 2 && a.protection >= 2)
            {
                found.push(&text::WORE_ARMOR);
            }
            if data
                .armor_profile(kind)
                .is_some_and(|p| p.environmental_protection(0) >= 2)
            {
                found.push(&text::WORE_MASK);
            }
        }
        if world.load().storage_ml >= self.initial.world.load().storage_ml + 5000 {
            found.push(&text::WORE_STORAGE);
        }
        if let Some(gun) = world.wielded_ranged() {
            found.push(&text::GUN_LOAD);
            if gun.rounds > 0 {
                found.push(&text::GUN_FIRE);
            }
        }
        let doses = [
            ("codeine", &text::TOOK_PAINKILLER),
            ("cig", &text::TOOK_CIG),
            ("water", &text::DRANK_WATER),
        ];
        let by_dose = world.in_wave(gates::MISC_TUTORIAL_DOSES);
        if let Some((Outcome::Consumed(kind), _)) = mission.last.filter(|_| by_dose) {
            let kind = data.item_id(kind);
            found.extend(doses.iter().filter(|d| d.0 == kind).map(|d| d.1));
        }
        // Used up on the ground floor, where all of these start.
        if !mission.in_basement() {
            let doses = doses.into_iter().filter(|_| !by_dose);
            for (id, lesson) in doses.chain([("bubblewrap", &text::ACT_BUBBLEWRAP)]) {
                let before = self
                    .initial
                    .world
                    .instances()
                    .filter(|it| data.item_id(it.kind) == id)
                    .map(|it| u32::from(it.count))
                    .sum::<u32>();
                if units(self, id) < before {
                    found.push(lesson);
                }
            }
        }
        if units(self, "grenade_act") > 0 {
            found.push(&text::ACT_GRENADE);
        }
        found
    }

    /// BN places these zombies at offsets from the survivor. A square that
    /// takes none, such as a wall, is replaced by the nearest free one.
    fn lesson_zombies(&mut self, offsets: &[(i32, i32)]) {
        let world = &mut self.mission.world;
        let here = world.player();
        let size = i32::from(crate::mission::tutorial::SIZE);
        for &(dx, dy) in offsets {
            let aim = (i32::from(here.x) + dx, i32::from(here.y) + dy);
            let mut squares: Vec<(i32, i32)> = (1..size - 1)
                .flat_map(|y| (1..size - 1).map(move |x| (x, y)))
                .filter(|&(x, y)| {
                    let near = (x - i32::from(here.x))
                        .abs()
                        .max((y - i32::from(here.y)).abs());
                    near >= 3
                })
                .collect();
            squares.sort_by_key(|&(x, y)| (x - aim.0).pow(2) + (y - aim.1).pow(2));
            // A refused square changes nothing.
            squares.into_iter().any(|(x, y)| {
                let at = Point {
                    x: x as u16,
                    y: y as u16,
                };
                world.spawn_tutorial_zombie(at).is_ok()
            });
        }
    }

    /// The key of an action in the key table of a screen, found by its
    /// English name.
    fn key_in(&mut self, mode: Mode, label: &str) -> String {
        let was = std::mem::replace(&mut self.mode, mode);
        let (_, actions) = Language::En.actions(self);
        self.mode = was;
        actions
            .into_iter()
            .find(|&(_, name)| name == label)
            .map_or_else(|| "F1".into(), |(key, _)| key.to_string())
    }

    /// Every name that a lesson can hold.
    pub(crate) fn lesson_keys(&mut self) -> Keys {
        let mut keys = Keys::new();
        let table = [
            ("wait", Mode::Move, "Pause"),
            ("open", Mode::Move, "Open door"),
            ("shut", Mode::Move, "Close door"),
            ("nearby", Mode::Move, "Nearby"),
            ("gear", Mode::Move, "Gear"),
            ("homestead", Mode::Move, "Homestead"),
            ("tactics", Mode::Move, "Tactics"),
            ("character", Mode::Move, "Character"),
            ("aim", Mode::Move, "Aim"),
            ("light", Mode::Move, "Flashlight"),
            ("bash", Mode::Homestead, "Bash"),
            ("fill", Mode::Homestead, "Fill"),
            ("butcher", Mode::Tactics, "Butcher"),
            ("pick", Mode::Nearby, "Pick up"),
            ("equip", Mode::Carried, "Equip"),
            ("drop", Mode::Carried, "Drop"),
            ("throw", Mode::Carried, "Throw"),
            ("fire", Mode::Aim, "Fire"),
            ("reload", Mode::Aim, "Reload"),
            ("unload", Mode::Aim, "Unload"),
            ("prev", Mode::Aim, "Prev target"),
            ("next", Mode::Aim, "Next target"),
        ];
        for (name, mode, label) in table {
            let key = self.key_in(mode, label);
            keys.insert(name, key);
        }
        if self.mission.world.needs().is_some() {
            keys.insert("eat", "!".into());
        }
        if let Some(key) = crate::controls::look::PANEL.key {
            keys.insert("look", key.to_string());
        }
        for (name, key) in ["down", "up"]
            .into_iter()
            .zip(crate::view::actions::STAIR_KEYS)
        {
            keys.insert(name, key.to_string());
        }
        // The use list has no key of its own: the menu of F1 opens it.
        let (ko, en) = crate::controls::uses::PANEL.label;
        let language = self.export_language();
        keys.insert("use", language.text(ko, en).into());
        keys.insert("menu", "F1".into());
        keys.insert("close_card", CLOSE_KEYS.into());
        keys.insert("moves", move_keys(language));
        keys
    }
}

/// The keys of each direction, read from the table of the movement keys.
pub(crate) fn move_keys(language: Language) -> String {
    let mut directions = BTreeSet::new();
    let mut lines = Vec::new();
    for (direction, ko, en) in [
        (crt_core::Direction::North, "북", "N"),
        (crt_core::Direction::South, "남", "S"),
        (crt_core::Direction::West, "서", "W"),
        (crt_core::Direction::East, "동", "E"),
        (crt_core::Direction::NorthWest, "북서", "NW"),
        (crt_core::Direction::NorthEast, "북동", "NE"),
        (crt_core::Direction::SouthWest, "남서", "SW"),
        (crt_core::Direction::SouthEast, "남동", "SE"),
    ] {
        let keys: String = ('a'..='z')
            .chain('0'..='9')
            .filter(|&key| super::direction_for_key(key) == Some(direction))
            .collect();
        if directions.insert(keys.clone()) {
            lines.push(format!("{} {keys}", language.text(ko, en)));
        }
    }
    lines.join(", ")
}

#[cfg(test)]
mod tests;
