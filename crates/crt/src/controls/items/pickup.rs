//! BN's classic pickup screen. Selection, quantities and filters are free.
//! Only the physical items taken make it into the replay.
use std::{
    collections::{BTreeMap, BTreeSet},
    rc::Rc,
};

use anyhow::{bail, ensure, Context, Result};
use crt_core::{
    Action, Direction, ItemInstance, Outcome, PickupGear, PickupProblem, Point,
    TransferPlace as Place, World,
};
use serde::{Deserialize, Serialize};

use super::{selector, ItemMenu, Mode, Session, Sort};
use crate::{
    controls::{
        interrupt::{Distraction, Heed, Rest, Task},
        look,
        panels::{Deed, Step},
        rest::Look,
        transfer, Notice,
    },
    messages::Message,
    view::{marks::Tone, transfer::left_behind, Language},
};

#[cfg(test)]
mod reach_tests;
#[cfg(test)]
mod tests;

/// PICKUP reserves f/F for the filter, hjkl for navigation, w/W for gear
/// and q/Q for closing. Remaining keys refer to the filtered list.
const LETTERS: &[u8] = b"abcdegimnoprstuvxyzABCDEGHIJKLMNOPRSTUVXYZ:;";
pub(crate) const PAGE: usize = 16;

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
enum Source {
    #[default]
    Nearby,
    ChooseCargo,
    ChooseGround,
    Cargo,
    Ground,
}

/// A fresh answer must refer to the same item, ground square and hands.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Overflow {
    at: Point,
    pub(crate) held: Option<u64>,
    pub(crate) disposing: bool,
    /// Only a marked pile needs a quantity in addition to its first id.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    materials: Option<u32>,
    /// A bag with marked things around it, which are part of the question.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    group: bool,
}

/// The legacy nearby list folds letter case. Give each explicit outcome
/// its own replay key, keeping the old comma, id and dot unchanged.
const GEAR_KEYS: [(char, PickupGear); 8] = [
    ('e', PickupGear::Wear),
    ('x', PickupGear::Wield),
    ('+', PickupGear::StowAndWield),
    ('-', PickupGear::DropAndWield),
    ('&', PickupGear::WearAndWield),
    ('_', PickupGear::Spill),
    ('|', PickupGear::Hold),
    ('~', PickupGear::Use),
];
/// And one for each worn holster that takes the weapon, in their order.
const HOLSTER_KEYS: [char; 6] = ['#', '%', '<', '>', '^', '$'];

fn holsters<'a>(world: &'a World<'_>) -> impl Iterator<Item = (char, u64)> + 'a {
    let held = world.weapon_instance().into_iter();
    let worn = held.flat_map(|held| world.worn_holsters_for(held));
    HOLSTER_KEYS.into_iter().zip(worn)
}

/// Whether one command takes a thing from where it lies.
fn hand_reach(world: &World) -> bool {
    world.in_wave(crt_core::gates::ITEMS_HAND_REACH)
}

pub(in crate::controls) fn recorded_gear(world: &World, key: char) -> Option<PickupGear> {
    if HOLSTER_KEYS.contains(&key) {
        let holster = holsters(world).find(|h| h.0 == key)?;
        return Some(PickupGear::HolsterAndWield(holster.1));
    }
    GEAR_KEYS.iter().find(|p| p.0 == key).map(|p| p.1)
}

fn gear_record(world: &World, gear: PickupGear) -> Option<char> {
    if let PickupGear::HolsterAndWield(id) = gear {
        return holsters(world).find(|h| h.1 == id).map(|h| h.0);
    }
    GEAR_KEYS.iter().find(|p| p.1 == gear).map(|p| p.0)
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Answer {
    Gear(PickupGear),
    /// Opens the second question, about the weapon.
    Dispose,
    /// The bag without the things around it.
    Alone,
}

/// An entry of either question.
#[derive(Clone, Copy, Debug)]
pub(crate) struct GearChoice {
    pub(crate) key: char,
    pub(crate) answer: Answer,
    /// BN shows an impossible answer in grey.
    pub(crate) enabled: bool,
}

impl Overflow {
    /// A delayed disposal button cannot release a different weapon.
    pub(crate) fn command(self, id: u64, key: char) -> String {
        let old = self.held.unwrap_or_default();
        match self.materials {
            Some(amount) => format!("overflow/{id}/{old}/{amount}/{key}"),
            None => format!("overflow/{id}/{old}/{key}"),
        }
    }

    /// Why the survivor cannot simply take it.
    pub(crate) fn problem(
        self,
        world: &World,
        id: u64,
        list: &PickupMenu,
    ) -> Option<PickupProblem> {
        match self.materials {
            Some(amount) => world.material_problem(id, amount),
            None if self.group => world.bag_problem(id, &list.things_of(world, id)),
            None => world.pickup_problem(id),
        }
    }

    pub(crate) fn target_name(self, name: String) -> String {
        match self.materials {
            Some(amount) => format!("{name} ({amount})"),
            None => name,
        }
    }

    /// The entries of BN `handle_problematic_pickup`, or those of
    /// `Character::dispose_item`, in their order.
    pub(crate) fn choices(self, world: &World, id: u64) -> Vec<GearChoice> {
        use PickupGear::*;
        let Some(item) = world.instance(id).or_else(|| world.cargo_item(id)) else {
            return vec![];
        };
        if self.held != world.weapon_instance() || world.reach_square(id) != Some(self.at) {
            return vec![];
        }
        let stack = self
            .materials
            .map(|amount| world.material_wield_choices(id, amount));
        let can = |gear| match &stack {
            Some(choices) => choices.contains(&gear),
            None => matches!(
                world.pickup_equip_preview(id, gear),
                Outcome::Worn(_) | Outcome::Wielded(_) | Outcome::PickedUp(_)
            ),
        };
        let choice = |key, gear| GearChoice {
            key,
            answer: Answer::Gear(gear),
            enabled: can(gear),
        };
        let mut disposals = vec![
            choice('1', StowAndWield),
            choice('2', DropAndWield),
            choice('3', WearAndWield),
        ];
        // BN gives a holster its own letter. One without it takes a digit.
        let mut digits = '4'..='9';
        for (_, holster) in holsters(world) {
            let letter = world
                .item_letter(holster)
                .filter(|c| c.is_ascii_alphabetic() && !matches!(c, 'q' | 'Q'));
            if let Some(key) = letter.or_else(|| digits.next()) {
                disposals.push(choice(key, HolsterAndWield(holster)));
            }
        }
        if self.disposing {
            return disposals;
        }
        let mut choices = Vec::new();
        let wearable = world.armor_stats(item.kind).is_some() || world.has_sling(id);
        if self.materials.is_none() && wearable {
            choices.push(choice('W', Wear));
        }
        choices.push(match self.held {
            Some(_) => GearChoice {
                key: 'w',
                answer: Answer::Dispose,
                enabled: disposals.iter().any(|choice| choice.enabled),
            },
            None => choice('w', Wield),
        });
        if self.group {
            choices.push(GearChoice {
                key: 'e',
                answer: Answer::Alone,
                enabled: world.pickup_problem(id).is_none()
                    && matches!(world.pickup_preview(id), Outcome::PickedUp(_)),
            });
        }
        if self.materials.is_none() && world.filled_bucket(id) {
            choices.push(choice('s', Spill));
        }
        choices
    }

    /// Whether the question has any answer.
    fn possible(self, world: &World, id: u64) -> bool {
        self.choices(world, id).iter().any(|choice| choice.enabled)
    }

    /// The answer of a key that is possible now.
    fn answer(self, world: &World, id: u64, key: char) -> Option<GearChoice> {
        let mut choices = self.choices(world, id).into_iter();
        choices.find(|choice| choice.key == key && choice.enabled)
    }
}

/// What one move takes.
#[derive(Clone, Copy, Eq, PartialEq)]
enum Batch {
    Single,
    Materials(u32),
    /// A bag with its marked things.
    Group,
}

#[derive(Clone, Debug, Default, Eq, PartialEq, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub(crate) struct PickupMenu {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) overflow: Option<Overflow>,
    source: Source,
    /// A directional pickup retains its edge even after a checkpoint.
    #[serde(skip_serializing_if = "Option::is_none")]
    edge: Option<Direction>,
    /// Keep partial choices attached to the underlying item when filtering.
    marks: BTreeMap<u64, u32>,
    pub(crate) quantity: u32,
    pub(crate) extended: Option<String>,
    /// A canceled or empty filter restores the previous list and cursor.
    previous_filter: Option<String>,
}

/// The part of a pickup list that something came before.
#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct PickupRest {
    list: PickupMenu,
    /// The square of a list for a single one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    at: Option<Point>,
    /// BN offers a swap only once.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    offered_swap: bool,
    /// The bag has the item, and the hands or the body still wait for it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    equip: Option<Equip>,
}

/// What the `w` or `W` of the list does with an item once it is in the bag.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Equip {
    id: u64,
    key: char,
}

impl Equip {
    fn valid(self, world: &World) -> bool {
        matches!(self.key, 'w' | 'W')
            && world
                .instance(self.id)
                .is_some_and(|it| it.position.is_none() && !it.equipped)
    }
}

impl PickupRest {
    fn menu(self) -> ItemMenu {
        ItemMenu {
            pickup_at: self.at,
            pickup: Some(self.list),
            ..Default::default()
        }
    }

    pub(in crate::controls) fn valid(&self, world: &World) -> bool {
        if let Some(equip) = self.equip {
            return equip.valid(world) && self.list == PickupMenu::default();
        }
        let menu = self.clone().menu();
        self.count() > 0
            && self.list.overflow.is_none()
            && self.list.valid(&menu, Mode::Nearby)
            && self.list.valid_source(&menu, world)
    }

    /// Whether everything is in the bag and only the hands or the body wait.
    pub(in crate::controls) fn equips(&self) -> bool {
        self.equip.is_some()
    }

    pub(in crate::controls) fn count(&self) -> u32 {
        let marks = self.list.marks.values().copied();
        marks.fold(0, u32::saturating_add)
    }
}

/// The first of these items that lies at that place, and the units of all that
/// do.
fn still_there(
    world: &World,
    edge: Option<Direction>,
    place: Place,
    ids: &[u64],
) -> (Option<u64>, u32) {
    let view;
    let world = match edge {
        Some(dir) => match world.neighbor_transfer_view(dir) {
            Some((there, _)) => {
                view = there;
                &view
            }
            None => return (None, 0),
        },
        None => world,
    };
    let there: BTreeSet<u64> = world.place_items(place).into_iter().collect();
    let left = || ids.iter().copied().filter(|id| there.contains(id));
    let units = left().map(|id| world.item_units(id));
    (left().next(), units.fold(0, u32::saturating_add))
}

pub(crate) struct PickupRow<'a> {
    /// A view of the ground across a map boundary, shared by all its rows.
    /// Only the direction and physical ids can be used for a real pickup.
    edge: Option<(Direction, Rc<World<'a>>)>,
    pub(crate) item: ItemInstance,
    pub(crate) units: u32,
    pub(crate) marked: u32,
    /// The same stack may span adjacent squares and cargo holds. Keep
    /// the original per-place groups for replaying partial transfers.
    parts: Vec<(Place, Vec<u64>)>,
    /// The bag that these items were put down with. A bag names itself.
    bag: Option<u64>,
    /// The rows of the things around a bag and their units.
    things: Vec<(u64, u32)>,
    /// BN's mark before a thing that belongs to a bag.
    pub(crate) tie: Option<Tie>,
}

/// How much of a group is marked.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Tie {
    /// The bag with everything around it.
    Whole,
    /// The bag, but not everything.
    Part,
    /// Not the bag, so that this thing goes on its own.
    Loose,
}

impl<'a> PickupRow<'a> {
    pub(crate) fn source<'b>(&'b self, local: &'b World<'a>) -> &'b World<'a> {
        self.edge.as_ref().map_or(local, |(_, view)| view)
    }

    pub(crate) fn mission<'b>(
        &self,
        local: &'b crate::mission::Mission<'a>,
    ) -> std::borrow::Cow<'b, crate::mission::Mission<'a>> {
        if let Some((_, view)) = &self.edge {
            let mut preview = local.clone();
            preview.world = (**view).clone();
            std::borrow::Cow::Owned(preview)
        } else {
            std::borrow::Cow::Borrowed(local)
        }
    }

    pub(crate) fn hotkey(&self, index: usize) -> String {
        let n = LETTERS.len();
        if index < n {
            return char::from(LETTERS[index]).to_string();
        }
        let offset = index - n;
        if offset / n < n {
            format!(
                "`{}{}",
                char::from(LETTERS[offset / n]),
                char::from(LETTERS[offset % n])
            )
        } else {
            String::new()
        }
    }

    pub(crate) fn dimensions(&self, world: &World<'a>, mut count: u32) -> (u64, u64) {
        let world = self.source(world);
        let mut weight = 0_u64;
        let mut volume = 0_u64;
        for &id in self.parts.iter().flat_map(|(_, ids)| ids) {
            if count == 0 {
                break;
            }
            let units = world.item_units(id).min(count);
            let (mg, ml) = world.transfer_dimensions(id, units);
            weight = weight.saturating_add(mg);
            volume = volume.saturating_add(ml);
            count -= units;
        }
        (weight, volume)
    }
}

fn location(world: &World, place: Place) -> Option<Point> {
    match place {
        Place::Bag => None,
        Place::Ground(at) => Some(at),
        Place::Hold { vehicle, part } => world.transfer_hold_square(vehicle, part),
    }
}

fn sources<'a>(
    world: &'a World<'_>,
    target: Option<Point>,
) -> impl Iterator<Item = (Place, Point)> + 'a {
    world
        .transfer_places()
        .into_iter()
        .filter_map(move |place| {
            let at = location(world, place)?;
            if target.is_some_and(|p| p != at) || world.vehicle_wall(world.player(), at) {
                return None;
            }
            world
                .place_items(place)
                .into_iter()
                .any(|id| world.item_units(id) > 0)
                .then_some((place, at))
        })
}

fn initial_source(world: &World, target: Option<Point>, edge: Option<Direction>) -> Option<Source> {
    if let Some(dir) = edge {
        if target.is_some() {
            return None;
        }
        let (view, at) = world.neighbor_pickup_view(dir)?;
        return local_source(&view, Some(at));
    }
    local_source(world, target).or_else(|| {
        (target.is_none()
            && Direction::ALL.into_iter().any(|dir| {
                world
                    .neighbor_pickup_view(dir)
                    .is_some_and(|(view, at)| local_source(&view, Some(at)).is_some())
            }))
        .then_some(Source::Nearby)
    })
}

fn local_source(world: &World, target: Option<Point>) -> Option<Source> {
    let mut ground = false;
    let mut cargo = false;
    for (place, _) in sources(world, target) {
        if target.is_none() {
            return Some(Source::Nearby);
        }
        match place {
            Place::Ground(_) => ground = true,
            Place::Hold { .. } => cargo = true,
            Place::Bag => unreachable!(),
        }
    }
    match (cargo, ground) {
        (false, false) => None,
        (true, true) => Some(Source::ChooseCargo),
        (false, true) => Some(Source::Ground),
        (true, false) => Some(Source::Cargo),
    }
}

impl PickupMenu {
    /// Searching all nearby stacks, the cargo and the ground at the
    /// same square are distinct edits. An edge has no local target.
    pub(super) fn filter_source(&self, target: Option<Point>) -> Option<String> {
        if self.overflow.is_some() {
            return None;
        }
        let source = match self.source {
            Source::Nearby => return Some("all".into()),
            Source::Cargo => "cargo",
            Source::Ground => "ground",
            Source::ChooseCargo | Source::ChooseGround => return None,
        };
        match (target, self.edge) {
            (Some(at), None) => Some(format!("{source}:{},{}", at.x, at.y)),
            (None, Some(dir)) => Some(format!("{source}:edge:{}", crate::controls::step_key(dir))),
            _ => None,
        }
    }

    pub(crate) fn choose_cargo(&self) -> Option<bool> {
        match self.source {
            Source::ChooseCargo => Some(true),
            Source::ChooseGround => Some(false),
            _ => None,
        }
    }

    pub(super) fn valid(&self, menu: &ItemMenu, mode: Mode) -> bool {
        #[cfg(feature = "lua")]
        if menu.callback_key.is_some() {
            return false;
        }
        mode == Mode::Nearby
            && menu.selector.is_none()
            && menu.letter.is_none()
            && menu.maintenance.is_none()
            && !menu.deploying
            && !menu.gun_mods
            && !menu.confirm_meal
            && !menu.aiming
            && !menu.typing_id
            && menu.count.is_none()
            && menu.power.is_none()
            && menu.pour_from.is_none()
            && menu.sort == Sort::Id
            && menu.editing == self.previous_filter.is_some()
            && self.previous_filter.as_ref().map_or(true, |text| {
                text.len() <= 64 && text.chars().all(|ch| menu.filter_char(ch))
            })
            && self.extended.as_ref().map_or(true, |text| {
                !menu.editing && text.len() <= 1 && text.bytes().all(|b| LETTERS.contains(&b))
            })
            && (self.overflow.is_none()
                || (matches!(self.source, Source::Ground | Source::Nearby | Source::Cargo)
                    && self.edge.is_none()
                    && menu.id.is_some_and(|id| self.marks.contains_key(&id))
                    && menu.filter.is_empty()
                    && !menu.editing
                    && self.quantity == 0
                    && self.extended.is_none()))
            && (self.choose_cargo().is_none()
                || (menu.id.is_none()
                    && menu.filter.is_empty()
                    && !menu.editing
                    && self.marks.is_empty()
                    && self.quantity == 0
                    && self.extended.is_none()))
    }

    pub(super) fn valid_source(&self, menu: &ItemMenu, world: &World) -> bool {
        if world.is_riding() || world.mutation_powered("SHELL2") || world.hp() == 0 {
            return false;
        }
        let Some(source) = initial_source(world, menu.pickup_at, self.edge) else {
            return false;
        };
        if source != self.source
            && !(source == Source::ChooseCargo && self.source != Source::Nearby)
        {
            return false;
        }
        if self.choose_cargo().is_some() {
            return true;
        }
        if let (Some(choice), Some(id)) = (self.overflow, menu.id) {
            // The terminal can name any physical copy on this square, even
            // one that is not first in the grouped web row.
            if choice.materials.is_none()
                && self.source == Source::Ground
                && menu.pickup_at == Some(choice.at)
                && self.marks.len() == 1
                && self.marks.get(&id) == Some(&world.item_units(id))
            {
                return world.place_items(Place::Ground(choice.at)).contains(&id)
                    && choice.possible(world, id);
            }
        }
        let rows = if self.overflow.is_some() {
            menu.marked_pickups(world)
        } else {
            menu.pickup_groups(world)
        };
        if let Some(choice) = self.overflow {
            let Some(row) = rows.first() else {
                return false;
            };
            if menu.id != Some(row.item.id)
                || row.edge.is_some()
                || match choice.materials {
                    Some(amount) => {
                        let units = row.parts[0]
                            .1
                            .iter()
                            .map(|&id| world.item_units(id))
                            .fold(0, u32::saturating_add);
                        amount != row.marked.min(units)
                    }
                    None => row.marked < world.item_units(row.item.id),
                }
                || (choice.group && self.things_of(world, row.item.id).is_empty())
                || !choice.possible(world, row.item.id)
            {
                return false;
            }
        }
        let marks = rows.iter().filter(|row| row.marked > 0).count();
        marks == self.marks.len()
            && rows.iter().all(|row| row.marked <= row.units)
            && rows.iter().any(|row| {
                menu.id.map_or(true, |id| row.item.id == id) && menu.pickup_visible(world, row)
            })
    }

    /// The marked things around a bag, by item.
    fn things_of(&self, world: &World, bag: u64) -> Vec<(u64, u32)> {
        let Some(at) = world.instance(bag).and_then(|it| it.position) else {
            return Vec::new();
        };
        let place = Place::Ground(at);
        let bags = world.bag_groups(place);
        let mut things = Vec::new();
        for ids in world.pickup_groups(place) {
            if ids[0] == bag || bags.get(&ids[0]) != Some(&bag) {
                continue;
            }
            let mut left = self.marks.get(&ids[0]).copied().unwrap_or_default();
            for id in ids {
                let units = world.item_units(id).min(left);
                if units == 0 {
                    break;
                }
                things.push((id, units));
                left -= units;
            }
        }
        things
    }

    /// Take the marks from the things around a bag.
    fn unmark_things(&mut self, world: &World, bag: u64) {
        let Some(at) = world.instance(bag).and_then(|it| it.position) else {
            return;
        };
        for (id, leader) in world.bag_groups(Place::Ground(at)) {
            if leader == bag && id != bag {
                self.marks.remove(&id);
            }
        }
    }

    fn mark(&mut self, row: &PickupRow, mark: bool) {
        self.extended = None;
        // BN `pick_up_from_items`: all things follow their bag, whole.
        for &(id, units) in &row.things {
            if mark {
                self.marks.insert(id, units);
            } else {
                self.marks.remove(&id);
            }
        }
        if mark {
            let amount = std::mem::take(&mut self.quantity);
            self.marks.insert(
                row.item.id,
                if amount == 0 {
                    row.units
                } else {
                    amount.min(row.units)
                },
            );
        } else {
            self.marks.remove(&row.item.id);
            self.quantity = 0;
        }
    }
}

impl ItemMenu {
    fn pickup_groups<'a>(&self, world: &World<'a>) -> Vec<PickupRow<'a>> {
        let Some(menu) = self.pickup.as_ref() else {
            return vec![];
        };
        if menu.choose_cargo().is_some() {
            return vec![];
        }
        let mut rows = Vec::new();
        if menu.edge.is_none() {
            Self::append_pickup_groups(&mut rows, menu, world, self.pickup_at, None);
        }
        if self.pickup_at.is_none() {
            for dir in Direction::ALL {
                if menu.edge.is_some_and(|edge| edge != dir) {
                    continue;
                }
                if let Some((view, at)) = world.neighbor_pickup_view(dir) {
                    let view = Rc::new(view);
                    Self::append_pickup_groups(
                        &mut rows,
                        menu,
                        &view,
                        Some(at),
                        Some((dir, view.clone())),
                    );
                }
            }
        }
        // Category and the untranslated name keep row letters stable on F2.
        let order = |source: &World, it: ItemInstance| {
            (
                source
                    .inventory_category(it.id)
                    .unwrap_or("other")
                    .to_owned(),
                source
                    .item_definition(it.kind)
                    .map_or("", |def| def.name.as_str())
                    .to_owned(),
                it.id,
            )
        };
        // The bags come first, each with its things after it.
        rows.sort_by_cached_key(|row| {
            let bag = row.bag.and_then(|id| world.instance(id));
            (
                bag.is_none(),
                bag.map(|bag| order(world, bag)),
                row.bag.is_some_and(|bag| bag != row.item.id),
                order(row.source(world), row.item),
            )
        });
        Self::tie_groups(&mut rows);
        rows
    }

    /// Tell each bag about its things, and each thing how much is marked.
    fn tie_groups(rows: &mut [PickupRow]) {
        struct Group {
            led: bool,
            whole: bool,
            things: Vec<(u64, u32)>,
        }
        let mut groups = BTreeMap::new();
        for row in rows.iter() {
            let Some(bag) = row.bag else { continue };
            let group = groups.entry(bag).or_insert(Group {
                led: false,
                whole: true,
                things: Vec::new(),
            });
            if bag == row.item.id {
                group.led = row.marked > 0;
            } else {
                group.whole &= row.marked == row.units;
                group.things.push((row.item.id, row.units));
            }
        }
        for row in rows {
            let Some(bag) = row.bag else { continue };
            let group = &groups[&bag];
            if bag == row.item.id {
                row.things = group.things.clone();
            } else {
                row.tie = Some(match (group.led, group.whole) {
                    (true, true) => Tie::Whole,
                    (true, false) => Tie::Part,
                    (false, _) => Tie::Loose,
                });
            }
        }
    }

    /// BN pops selected rows from the back. Honor that order when stacks
    /// on one square compete for space. Do not reorder gear or other sources.
    fn marked_pickups<'a>(&self, world: &World<'a>) -> Vec<PickupRow<'a>> {
        let mut rows = self.pickup_groups(world);
        rows.retain(|row| row.marked > 0);
        if rows.len() > 1
            && rows.iter().all(|row| {
                row.edge.is_none()
                    && row.parts.len() == 1
                    && matches!(row.parts[0].0, Place::Ground(_))
                    && row.parts[0].0 == rows[0].parts[0].0
                    && world.pack_charges(row.item.id).is_some()
                    && world.foreign_item(row.item.id).is_none()
            })
        {
            let load = world.load();
            let volume = rows
                .iter()
                .map(|row| row.dimensions(world, row.marked).1)
                .fold(load.volume_ml, u64::saturating_add);
            if volume > load.storage_ml {
                rows.reverse();
            }
        }
        rows
    }

    fn append_pickup_groups<'a>(
        rows: &mut Vec<PickupRow<'a>>,
        menu: &PickupMenu,
        world: &World<'a>,
        target: Option<Point>,
        edge: Option<(Direction, Rc<World<'a>>)>,
    ) {
        let first = rows.len();
        for (place, _) in sources(world, target) {
            if matches!(
                (menu.source, place),
                (Source::Cargo, Place::Ground(_)) | (Source::Ground, Place::Hold { .. })
            ) {
                continue;
            }
            // The list across a map boundary shows single things only.
            let (bags, groups) = match edge {
                Some(_) => (BTreeMap::new(), world.place_groups(place)),
                None => (world.bag_groups(place), world.pickup_groups(place)),
            };
            for ids in groups {
                let id = ids[0];
                let bag = bags.get(&id).copied();
                let Some(item) = world.instance(id).or_else(|| world.cargo_item(id)) else {
                    continue;
                };
                let units = ids
                    .iter()
                    .map(|&id| world.item_units(id))
                    .fold(0, u32::saturating_add);
                if units == 0 {
                    continue;
                }
                if let Some(stack) = rows[first..].iter_mut().find(|row| {
                    bag.is_none()
                        && row.bag.is_none()
                        && world.same_item_stack(row.item.id, id)
                        && world.foreign_item(row.item.id) == world.foreign_item(id)
                }) {
                    stack.units = stack.units.saturating_add(units);
                    stack.parts.push((place, ids));
                } else {
                    rows.push(PickupRow {
                        edge: edge.clone(),
                        item,
                        units,
                        marked: menu.marks.get(&id).copied().unwrap_or_default(),
                        parts: vec![(place, ids)],
                        bag,
                        things: Vec::new(),
                        tie: None,
                    });
                }
            }
        }
    }

    fn pickup_visible<'a>(&self, world: &World<'a>, row: &PickupRow<'a>) -> bool {
        let world = row.source(world);
        let filter = self
            .pickup
            .as_ref()
            .and_then(|menu| menu.previous_filter.as_ref())
            .unwrap_or(&self.filter);
        filter.is_empty() || selector::matches_filter(world, row.item, filter)
    }

    pub(crate) fn pickup_rows<'a>(&self, world: &World<'a>) -> Vec<PickupRow<'a>> {
        let mut rows = self.pickup_groups(world);
        rows.retain(|row| self.pickup_visible(world, row));
        rows
    }

    #[cfg(test)]
    pub(crate) fn pickup_load(&self, world: &World) -> (u32, crt_core::Load) {
        let (_, marked, load) = self.pickup_sheet_rows(world);
        (marked, load)
    }

    /// Selection also includes stacks hidden by a filter. Build the previews
    /// only once per sheet, then filter after accounting for every mark.
    pub(crate) fn pickup_sheet_rows<'a>(
        &self,
        world: &World<'a>,
    ) -> (Vec<PickupRow<'a>>, u32, crt_core::Load) {
        let mut rows = self.pickup_groups(world);
        let mut marked = 0_u32;
        let mut load = world.load();
        for row in &rows {
            let (mg, ml) = row.dimensions(world, row.marked);
            load.weight_mg = load.weight_mg.saturating_add(mg);
            load.volume_ml = load.volume_ml.saturating_add(ml);
            marked = marked.saturating_add(row.marked);
        }
        rows.retain(|row| self.pickup_visible(world, row));
        (rows, marked, load)
    }
}

impl Session<'_> {
    /// Both a full cargo hold and a ground stack can occupy one target.
    pub(crate) fn pickup_targets(&self) -> Vec<Point> {
        let mut positions = Vec::new();
        for (_, at) in sources(&self.mission.world, None) {
            if !positions.contains(&at) {
                positions.push(at);
            }
        }
        positions
    }

    pub(in crate::controls) fn begin_pickup_list(&mut self, target: Option<Point>) -> Result<()> {
        self.start_pickup(target, None, None)
    }

    /// Sources offered by vehicle examination must match the physical pickup list.
    pub(in crate::controls) fn vehicle_pickup_sources(world: &World, at: Point) -> (bool, bool) {
        if world.is_riding() || world.mutation_powered("SHELL2") {
            return (false, false);
        }
        match local_source(world, Some(at)) {
            Some(Source::ChooseCargo) => (true, true),
            Some(Source::Cargo) => (true, false),
            Some(Source::Ground) => (false, true),
            _ => (false, false),
        }
    }

    /// Examination already chose cargo or ground. Keep the original edge
    /// direction for the actual transfer, never a point on the parked map.
    pub(in crate::controls) fn begin_vehicle_pickup(
        &mut self,
        target: Option<Point>,
        edge: Option<Direction>,
        cargo: bool,
    ) -> Result<()> {
        ensure!(
            target.is_some() != edge.is_some(),
            "missing vehicle pickup target"
        );
        self.start_pickup(
            target,
            edge,
            Some(if cargo { Source::Cargo } else { Source::Ground }),
        )
    }

    pub(in crate::controls) fn has_neighbor_pickup(&self, dir: Direction) -> bool {
        initial_source(&self.mission.world, None, Some(dir)).is_some()
    }

    pub(in crate::controls) fn begin_neighbor_pickup(&mut self, dir: Direction) -> Result<()> {
        self.start_pickup(None, Some(dir), None)
    }

    fn start_pickup(
        &mut self,
        target: Option<Point>,
        edge: Option<Direction>,
        requested: Option<Source>,
    ) -> Result<()> {
        ensure!(
            self.mission.pickup_window() && !self.mission.phase.finished(),
            "pickup unavailable"
        );
        let world = &self.mission.world;
        let mut source = initial_source(world, target, edge);
        if let Some(requested) = requested {
            ensure!(
                source == Some(Source::ChooseCargo) || source == Some(requested),
                "that pickup source is gone"
            );
            source = Some(requested);
        }
        let blocked = world.is_riding() || world.mutation_powered("SHELL2");
        self.cancel();
        let message = if blocked {
            (
                "그곳에는 손이 닿지 않습니다.",
                "You cannot reach the items there.",
            )
        } else if let Some(source) = source {
            self.mode = Mode::Nearby;
            self.menu.pickup_at = target;
            self.menu.pickup = Some(PickupMenu {
                source,
                edge,
                ..Default::default()
            });
            return Ok(());
        } else if target.is_some() || edge.is_some() {
            (
                "그곳에는 주울 물품이 없습니다.",
                "There is nothing to pick up there.",
            )
        } else {
            (
                "근처에 집을 수 있는 것이 없습니다.",
                "There is nothing to pick up nearby.",
            )
        };
        self.observe_message(Message::new(Tone::Plain, message.0, message.1));
        Ok(())
    }

    /// Named commands keep P and R available as row letters. A stale click
    /// must still name a visible stack in the currently open pickup menu.
    pub(in crate::controls) fn pickup_choice(&mut self, choice: &str) -> Result<()> {
        ensure!(
            self.mission.asks_at_pickup()
                && !self.mission.phase.finished()
                && self.mode == Mode::Nearby
                && self.menu.pickup.is_some()
                && !self.editing()
                && self.theft.is_none(),
            "no pickup selection"
        );
        if let Some(prompt) = self.menu.pickup.as_ref().and_then(|p| p.overflow) {
            let id = self.menu.id.context("missing pickup item")?;
            let key = choice
                .rsplit('/')
                .next()
                .context("missing pickup choice")?
                .parse()?;
            ensure!(
                choice == prompt.command(id, key),
                "pickup item or weapon changed"
            );
            return self.pickup_overflow_key(key);
        }
        self.notice = None;
        if let Some(text) = choice.strip_prefix("key/") {
            let key = text.parse::<char>().context("invalid pickup key")?;
            return self.pickup_key(key);
        }
        let (id, amount) = if let Some(text) = choice.strip_prefix("quantity/") {
            let (id, count) = text.split_once('/').context("missing pickup quantity")?;
            ensure!(
                id.bytes().chain(count.bytes()).all(|b| b.is_ascii_digit()),
                "invalid pickup quantity"
            );
            (id, Some(count.parse::<u32>()?))
        } else {
            (
                choice
                    .strip_prefix("toggle/")
                    .context("unknown pickup choice")?,
                None,
            )
        };
        let id = id.parse::<u64>()?;
        let rows = self.menu.pickup_rows(&self.mission.world);
        let row = rows
            .iter()
            .find(|row| row.item.id == id)
            .context("pickup choice changed")?;
        let pick = self.menu.pickup.as_mut().unwrap();
        if let Some(count) = amount {
            // The quantity dialog belongs to the highlighted stack. Validate
            // before replacing its mark or consuming a pending keyboard count.
            ensure!(
                pick.extended.is_none()
                    && (1..=row.units).contains(&count)
                    && self.menu.id.unwrap_or(rows[0].item.id) == id,
                "pickup quantity changed"
            );
            pick.quantity = count;
        }
        self.menu.id = Some(id);
        pick.mark(row, amount.is_some() || row.marked == 0);
        Ok(())
    }

    fn leave_pickup(&mut self) {
        self.cancel();
        self.notice = Some(Notice::Kept(Message::new(
            Tone::Plain,
            "아무것도 하지 않습니다.",
            "Never mind.",
        )));
    }

    pub(super) fn pickup_key(&mut self, key: char) -> Result<()> {
        let menu = &mut self.menu;
        let pick = menu.pickup.as_mut().context("no pickup selection")?;
        if menu.editing {
            match key {
                '\u{1b}' => {
                    menu.filter = pick
                        .previous_filter
                        .take()
                        .context("no filter in progress")?;
                    menu.editing = false;
                }
                '\n' => {
                    let old = pick.previous_filter.take();
                    if menu.pickup_rows(&self.mission.world).is_empty() {
                        menu.pickup.as_mut().unwrap().previous_filter = old;
                        self.notice = Some(Notice::Kept(Message::new(
                            Tone::Plain,
                            "검색 결과가 없습니다.",
                            "Your filter returned no results.",
                        )));
                    } else {
                        menu.id = None;
                        menu.editing = false;
                    }
                }
                '\u{8}' => {
                    menu.filter.pop();
                }
                ch if !crate::view::screen::unprintable(ch)
                    && menu.filter.len() + ch.len_utf8() <= 64 =>
                {
                    menu.filter.push(ch)
                }
                _ => bail!("invalid pickup search"),
            }
            return Ok(());
        }
        if matches!(key, '\u{1b}' | 'q' | 'Q' | ' ') {
            if pick.extended.take().is_none() {
                self.leave_pickup();
            }
            return Ok(());
        }
        if pick.overflow.is_some() {
            // Repeating the Enter that confirmed the selection is harmless,
            // and a grey answer does nothing.
            let grey = pick.overflow.zip(menu.id).is_some_and(|(choice, id)| {
                let choices = choice.choices(&self.mission.world, id);
                choices.iter().any(|it| it.key == key && !it.enabled)
            });
            if key == '.' || grey {
                return Ok(());
            }
            return self.pickup_overflow_key(key);
        }
        if let Some(cargo) = pick.choose_cargo() {
            pick.source = match key {
                'k' | 'j' | 'h' | 'l' => {
                    if cargo {
                        Source::ChooseGround
                    } else {
                        Source::ChooseCargo
                    }
                }
                '1' | 'a' => Source::Cargo,
                '2' | 'b' => Source::Ground,
                '.' => {
                    if cargo {
                        Source::Cargo
                    } else {
                        Source::Ground
                    }
                }
                _ => bail!("choose where to pick up from"),
            };
            return Ok(());
        }
        if let Some(prefix) = pick.extended.as_mut() {
            // A two-letter prompt owns its input until accepted or canceled.
            // Navigation and select-all must not affect the list behind it.
            if key == '\u{8}' {
                prefix.pop();
                return Ok(());
            }
            if key == '.' {
                pick.extended = None;
                return Ok(());
            }
            if !key.is_ascii() || !LETTERS.contains(&(key as u8)) {
                return Ok(());
            }
        } else {
            match key {
                '0'..='9' => {
                    pick.quantity = pick
                        .quantity
                        .checked_mul(10)
                        .and_then(|n| n.checked_add(key.to_digit(10)?))
                        .context("quantity too large")?;
                    return Ok(());
                }
                '\u{8}' => {
                    pick.quantity /= 10;
                    return Ok(());
                }
                '/' | 'f' | 'F' => {
                    menu.editing = true;
                    pick.previous_filter = Some(menu.filter.clone());
                    return Ok(());
                }
                '`' => {
                    pick.extended = Some(String::new());
                    return Ok(());
                }
                '.' => return self.collect_marked(None),
                'W' | 'w' => return self.collect_marked(Some(key)),
                _ => {}
            }
        }
        let rows = self.menu.pickup_rows(&self.mission.world);
        ensure!(!rows.is_empty(), "empty pickup menu");
        let menu = &mut self.menu;
        let pick = menu.pickup.as_mut().unwrap();
        let cursor = rows
            .iter()
            .position(|row| Some(row.item.id) == menu.id)
            .unwrap_or(0);
        if key == ',' {
            let all = rows.iter().all(|row| row.marked > 0);
            for row in &rows {
                if all {
                    pick.marks.remove(&row.item.id);
                } else {
                    pick.marks.insert(row.item.id, row.units);
                }
            }
            pick.quantity = 0;
            return Ok(());
        }
        let n = rows.len();
        let pos = match key {
            'k' => (cursor + n - 1) % n,
            'j' => (cursor + 1) % n,
            '{' => 0,
            '}' => n - 1,
            '[' => {
                if cursor < PAGE {
                    (n - 1) / PAGE * PAGE
                } else {
                    (cursor / PAGE - 1) * PAGE
                }
            }
            ']' => {
                let next = (cursor / PAGE + 1) * PAGE;
                if next < n {
                    next
                } else {
                    0
                }
            }
            'h' | 'l' => {
                let row = &rows[cursor];
                if (key == 'l') == (row.marked == 0) {
                    pick.mark(row, key == 'l');
                }
                cursor
            }
            _ => {
                let index = LETTERS
                    .iter()
                    .position(|&b| char::from(b) == key)
                    .context("invalid pickup letter")?;
                let index = match pick.extended.take() {
                    None => index,
                    Some(s) if s.is_empty() => {
                        pick.extended = Some(key.to_string());
                        return Ok(());
                    }
                    Some(s) => {
                        let prefix = LETTERS
                            .iter()
                            .position(|&b| b == s.as_bytes()[0])
                            .context("invalid pickup prefix")?;
                        LETTERS.len() * (prefix + 1) + index
                    }
                };
                let Some(row) = rows.get(index) else {
                    return Ok(());
                };
                pick.mark(row, row.marked == 0);
                index
            }
        };
        menu.id = Some(rows[pos].item.id);
        Ok(())
    }

    /// The terminal's single-item list accepts physical ids. An old replay
    /// of that same command already chose its equipment and must not pause.
    pub(super) fn ask_single_pickup(&mut self, item: ItemInstance) -> bool {
        let mut pickup = PickupMenu {
            source: Source::Ground,
            ..Default::default()
        };
        self.ask_pickup_capacity(
            item.id,
            self.mission.world.item_units(item.id),
            &mut pickup,
            item.position,
            false,
            Batch::Single,
        )
    }

    /// BN offers a swap only once per batch. Stop before any unconfirmed
    /// item and retain remaining selections across either question.
    fn ask_pickup_capacity(
        &mut self,
        id: u64,
        remaining: u32,
        pending: &mut PickupMenu,
        target: Option<Point>,
        offered_swap: bool,
        batch: Batch,
    ) -> bool {
        let world = &self.mission.world;
        let materials = match batch {
            Batch::Materials(amount) => Some(amount),
            _ => None,
        };
        let several = batch != Batch::Single;
        let choice = Overflow {
            at: world
                .instance(id)
                .and_then(|it| it.position)
                .expect("reachable pickup"),
            held: world.weapon_instance(),
            disposing: false,
            materials,
            group: batch == Batch::Group,
        };
        let Some(problem) = choice.problem(world, id, pending) else {
            return false;
        };
        if !choice.possible(world, id) {
            let equips = matches!(
                world.pickup_preview(id),
                Outcome::Worn(_) | Outcome::Wielded(_)
            );
            let message = match problem {
                PickupProblem::Filled => {
                    let data = world.map().catalog();
                    let kind = world.instance(id).expect("checked pickup").kind;
                    let name = |lang: Language| lang.item_name_by_id(data, world.item_id(kind));
                    let [ko, en] = [Language::Ko, Language::En].map(name);
                    Message::new(
                        Tone::Warn,
                        &format!("{ko}(이)가 비어 있지 않으면 보관할 수 없습니다."),
                        &format!("Can't stash {en} while it's not empty"),
                    )
                }
                PickupProblem::TooHeavy if several => {
                    Message::new(Tone::Warn, "너무 무겁습니다.", "It is too heavy.")
                }
                PickupProblem::NoRoom if equips || several => Message::new(
                    Tone::Warn,
                    "수납 공간이 부족하고 장비할 수도 없습니다.",
                    "You have no room to store or equip that item.",
                ),
                // The pickup itself is refused and says why.
                _ => return false,
            };
            self.observe_message(message);
            return true;
        }
        if !offered_swap {
            pending.marks.insert(id, remaining);
            pending.overflow = Some(choice);
            pending.quantity = 0;
            pending.extended = None;
            self.mode = Mode::Nearby;
            self.menu = ItemMenu {
                id: Some(id),
                pickup_at: target,
                pickup: Some(std::mem::take(pending)),
                ..Default::default()
            };
        }
        true
    }

    /// Take the item in hand once the drink that was there has its place. The
    /// empty vessel goes into the bag, unless it was dropped. A pile comes
    /// whole, and a bag brings the `things` around it that still lie there.
    pub(in crate::controls) fn hold_pickup(
        &mut self,
        id: u64,
        pile: Option<u32>,
        things: &[(u64, u32)],
    ) -> Result<()> {
        let world = &self.mission.world;
        let gear = match world.weapon_instance() {
            Some(_) => PickupGear::StowAndWield,
            None => PickupGear::Wield,
        };
        if let Some(amount) = pile {
            if world.material_wield_choices(id, amount).contains(&gear) {
                let key = if gear == PickupGear::Wield { 'w' } else { '1' };
                self.wield_pile(id, amount, key)?;
            }
            return Ok(());
        }
        if !matches!(world.pickup_equip_preview(id, gear), Outcome::Wielded(_)) {
            return Ok(());
        }
        let at = world.instance(id).and_then(|it| it.position);
        let bags = at.map_or_else(BTreeMap::new, |at| world.bag_groups(Place::Ground(at)));
        let things: Vec<_> = things
            .iter()
            .copied()
            .filter(|&(thing, units)| {
                bags.get(&thing) == Some(&id) && world.item_units(thing) >= units
            })
            .collect();
        if things.is_empty() {
            return self.reach_for(id, gear).map(|_| ());
        }
        let record = gear_record(world, gear);
        self.cancel();
        self.take_bag(id, &things, record)
    }

    /// Take an item from where it lies in one command, so that nothing comes
    /// between the pickup and what follows. True if the survivor slept.
    pub(in crate::controls) fn reach_for(&mut self, id: u64, gear: PickupGear) -> Result<bool> {
        let record = gear_record(&self.mission.world, gear).context("unrecorded gear")?;
        self.cancel();
        self.mode = Mode::Nearby;
        self.menu.id = Some(id);
        self.request_item(record, Action::EquipPickup(id, gear))?;
        self.settle()
    }

    /// BN `pick_one_up` with a preferred option: `w` and `W` of the list bring
    /// the item straight into the hands or onto the body. False leaves it to
    /// a pickup and a change of gear, one after the other. BN takes everything
    /// around a bag along when it goes on the body or into the hands.
    fn equip_from_list(&mut self, key: char, row: &PickupRow) -> Result<bool> {
        let world = &self.mission.world;
        let id = row.item.id;
        let at = world.reach_square(id);
        let Some(at) = at.filter(|_| row.edge.is_none() && hand_reach(world)) else {
            return Ok(false);
        };
        let held = world.weapon_instance();
        let gear = match (key, held) {
            ('W', _) => PickupGear::Wear,
            (_, None) => PickupGear::Wield,
            (_, Some(_)) => PickupGear::StowAndWield,
        };
        // BN takes the item with all of its charges.
        let pile = match &row.parts[..] {
            [(Place::Ground(_), ids), ..] if key == 'w' && ids.len() > 1 => {
                let units = ids.iter().map(|&id| world.item_units(id));
                let units = units.fold(0, u32::saturating_add);
                world.takes_as_pile(id, units).then_some(units)
            }
            _ => None,
        };
        let ready = match pile {
            Some(amount) => world.material_wield_choices(id, amount).contains(&gear),
            None => matches!(
                world.pickup_equip_preview(id, gear),
                Outcome::Worn(_) | Outcome::Wielded(_)
            ),
        };
        if key == 'w' && held.is_some() {
            let question = Overflow {
                at,
                held,
                disposing: true,
                materials: pile,
                group: !row.things.is_empty(),
            };
            if !question.possible(world, id) {
                return Ok(false);
            }
            // A drink in the hands first needs another place.
            if self.ask_to_dispose(look::Next::listed(id, pile, &row.things)) {
                return Ok(true);
            }
            if !ready {
                // The bag has no room for the weapon: ask where it goes.
                let units = pile.unwrap_or_else(|| self.mission.world.item_units(id));
                let menu = &mut self.menu;
                menu.id = Some(id);
                menu.filter.clear();
                let pick = menu.pickup.as_mut().context("no pickup list")?;
                pick.marks = BTreeMap::from([(id, units)]);
                pick.marks.extend(row.things.iter().copied());
                pick.quantity = 0;
                pick.overflow = Some(question);
                return Ok(true);
            }
        }
        match pile.filter(|_| ready) {
            _ if ready && !row.things.is_empty() => {
                let record = gear_record(&self.mission.world, gear);
                self.cancel();
                self.take_bag(id, &row.things, record)?;
            }
            Some(amount) => {
                self.cancel();
                self.wield_pile(id, amount, if held.is_some() { '1' } else { 'w' })?;
            }
            None if ready => {
                self.reach_for(id, gear)?;
            }
            None => {}
        }
        Ok(ready)
    }

    /// The command that takes this amount of a pile in hand.
    fn wield_pile(&mut self, first: u64, amount: u32, key: char) -> Result<()> {
        let row = transfer::item_row(first).context("unaddressable stack")?;
        let deed = Deed::Text {
            field: transfer::MATERIAL_WIELD.into(),
            text: format!("{amount} {key}"),
        };
        self.perform(&transfer::PANEL, row, deed).map(|_| ())
    }

    fn pickup_overflow_key(&mut self, key: char) -> Result<()> {
        let world = &self.mission.world;
        let id = self.menu.id.context("missing pickup item")?;
        let choice = self
            .menu
            .pickup
            .as_ref()
            .and_then(|p| p.overflow)
            .context("no capacity question")?;
        let answer = choice
            .answer(world, id, key)
            .context("unavailable pickup choice")?
            .answer;
        let gear = match answer {
            Answer::Gear(gear) => Some(gear),
            Answer::Alone => None,
            Answer::Dispose => {
                // A drink in the hands first needs another place.
                let list = self.menu.pickup.as_ref().context("no pickup list")?;
                let things = match choice.group {
                    true => list.things_of(world, id),
                    false => Vec::new(),
                };
                if self.ask_to_dispose(look::Next::listed(id, choice.materials, &things)) {
                    return Ok(());
                }
                self.menu.pickup.as_mut().unwrap().overflow = Some(Overflow {
                    disposing: true,
                    ..choice
                });
                return Ok(());
            }
        };
        let (record, action) = match gear {
            Some(gear) => (
                gear_record(world, gear).context("unrecorded gear")?,
                Action::EquipPickup(id, gear),
            ),
            None => ('.', Action::Pickup(id)),
        };
        let at = world.player();
        let zone = world.active_zone().to_owned();
        let (look, start) = (Look::new(world), world.elapsed_moves());
        let mut pending = self.menu.clone();
        let pick = pending.pickup.as_mut().unwrap();
        pick.overflow = None;
        let mut things = Vec::new();
        if choice.group {
            if gear.is_some() {
                things = pick.things_of(world, id);
            }
            pick.unmark_things(world, id);
        }
        let units = world.item_units(id);
        let taken = choice.materials.unwrap_or(units);
        let remaining = pick
            .marks
            .remove(&id)
            .context("unmarked pickup")?
            .checked_sub(taken)
            .context("invalid pickup quantity")?;
        if remaining > 0 {
            let next = self
                .menu
                .pickup_groups(world)
                .into_iter()
                .find(|row| row.item.id == id)
                .and_then(|row| {
                    row.parts
                        .into_iter()
                        .flat_map(|(_, ids)| ids)
                        .nth(taken.div_ceil(units) as usize)
                })
                .context("missing next pickup")?;
            pick.marks.insert(next, remaining);
        }
        pending.id = None;
        let more = !pick.marks.is_empty();
        self.cancel();
        let slept = if let Some(amount) = choice.materials {
            let key = match gear {
                Some(PickupGear::WearAndWield | PickupGear::HolsterAndWield(_)) => record,
                _ => key,
            };
            self.wield_pile(id, amount, key)?;
            self.mission.world.passed_out()
        } else if !things.is_empty() {
            self.take_bag(id, &things, Some(record))?;
            self.mission.world.passed_out()
        } else {
            self.mode = Mode::Nearby;
            self.menu.id = Some(id);
            self.request_item(record, action)?;
            self.settle()?
        };
        let world = &self.mission.world;
        if more
            && !slept
            && self.mode == Mode::Move
            && !self.mission.phase.finished()
            && world.player() == at
            && world.active_zone() == zone
            && matches!(
                self.mission.last,
                Some((
                    Outcome::Worn(_) | Outcome::Wielded(_) | Outcome::PickedUp(_),
                    _
                ))
            )
            && pending.valid_source(world, Mode::Nearby)
        {
            let rest = PickupRest {
                at: pending.pickup_at,
                list: pending.pickup.context("no pickup list")?,
                offered_swap: true,
                equip: None,
            };
            let ignored = BTreeSet::new();
            let again = self.heed_pickup((look, start), &ignored, None, rest.clone(), true);
            if again.is_none() {
                self.pick_up_rest(rest, &ignored)?;
            }
        }
        Ok(())
    }

    fn collect_marked(&mut self, gear: Option<char>) -> Result<()> {
        self.collect_remaining(gear, false, &BTreeSet::new())
    }

    pub(in crate::controls) fn pick_up_rest(
        &mut self,
        rest: PickupRest,
        ignored: &BTreeSet<Distraction>,
    ) -> Result<()> {
        if let Some(Equip { id, key }) = rest.equip {
            return self.equip_picked(id, key);
        }
        let offered_swap = rest.offered_swap;
        self.open_rest(rest);
        self.collect_remaining(None, offered_swap, ignored)
    }

    fn open_rest(&mut self, rest: PickupRest) {
        self.menu = rest.menu();
        self.mode = Mode::Nearby;
    }

    fn collect_remaining(
        &mut self,
        gear: Option<char>,
        offered_swap: bool,
        ignored: &BTreeSet<Distraction>,
    ) -> Result<()> {
        while self.collect_once(gear, offered_swap, ignored)? {}
        Ok(())
    }

    /// None to go on with the list after a piece, or what
    /// [`Session::collect_once`] returns. A piece is not whole if something
    /// stopped it on the way.
    fn heed_pickup(
        &mut self,
        (look, start): (Look, u64),
        ignored: &BTreeSet<Distraction>,
        gear: Option<char>,
        mut rest: PickupRest,
        whole: bool,
    ) -> Option<bool> {
        // The bag has the item. Ask about the hands or the body.
        let equips = rest.equip.is_some_and(|it| it.valid(&self.mission.world))
            && whole
            && hand_reach(&self.mission.world);
        if equips {
            rest.list = PickupMenu::default();
            rest.at = None;
        } else {
            rest.equip = None;
        }
        match self.heed(&look, start, ignored) {
            Heed::Calm | Heed::Ignored if whole => return None,
            Heed::Ignored if gear.is_none() => {
                self.open_rest(rest);
                return Some(true);
            }
            Heed::Ask(kind, reason) if gear.is_none() || equips => {
                let rest = Rest::Pickup(rest);
                self.ask_about_rest((kind, reason), Task::PickUp, ignored.clone(), rest);
            }
            // The item is in the bag, but not in the hands or on the body.
            Heed::Ask(_, reason) => self.observe_message(reason),
            Heed::Stop if self.asks_about_transfers() => {
                self.observe_message(left_behind(rest.count(), None));
            }
            _ => {}
        }
        Some(false)
    }

    /// True if the list is open again, because a piece ended early for a
    /// reason that the player ignores.
    fn collect_once(
        &mut self,
        gear: Option<char>,
        offered_swap: bool,
        ignored: &BTreeSet<Distraction>,
    ) -> Result<bool> {
        let world = &self.mission.world;
        let mut rows = if let Some(key) = gear {
            let mut row = self
                .menu
                .pickup_rows(world)
                .into_iter()
                .find(|row| self.menu.id.map_or(true, |id| id == row.item.id))
                .context("pick an item to equip")?;
            if self.equip_from_list(key, &row)? {
                return Ok(false);
            }
            let world = &self.mission.world;
            let preview = row
                .source(world)
                .pickup_gear_preview(row.parts[0].0, row.item.id);
            if !matches!(
                (key, preview),
                ('w', Outcome::Wielded(_)) | ('W', Outcome::Worn(_))
            ) {
                self.refuse_gear(key);
                return Ok(false);
            }
            row.marked = row.source(world).item_units(row.item.id);
            vec![row]
        } else {
            self.menu.marked_pickups(world)
        };
        if rows.is_empty() {
            self.leave_pickup();
            return Ok(false);
        }
        let world = &self.mission.world;
        let asks = self.asks_about_transfers();
        let here = world.player();
        let zone = world.active_zone().to_owned();
        let mut pending = self.menu.pickup.take().expect("open pickup list");
        let target = self.menu.pickup_at;
        self.cancel();
        let led: BTreeMap<_, _> = rows
            .iter()
            .filter(|row| row.bag == Some(row.item.id))
            .map(|row| {
                let bag = row.item.id;
                (bag, pending.things_of(&self.mission.world, bag))
            })
            .filter(|(_, things)| !things.is_empty())
            .collect();
        // They go with their bag and not in a move of their own.
        rows.retain(|row| {
            row.bag == Some(row.item.id) || !row.bag.is_some_and(|bag| led.contains_key(&bag))
        });
        let count = rows.len();
        for (index, row) in rows.into_iter().enumerate() {
            if let Some(things) = led.get(&row.item.id) {
                let bag = row.item.id;
                let world = &self.mission.world;
                if world.player() != here
                    || world.active_zone() != zone
                    || self.mission.phase.finished()
                    || self.mode != Mode::Move
                    || world.hp() == 0
                    || !(transfer::PANEL.available)(self)
                {
                    return Ok(false);
                }
                if self.ask_pickup_capacity(
                    bag,
                    1,
                    &mut pending,
                    target,
                    offered_swap,
                    Batch::Group,
                ) {
                    return Ok(false);
                }
                let world = &self.mission.world;
                let before = (Look::new(world), world.elapsed_moves());
                pending.marks.remove(&bag);
                pending.unmark_things(world, bag);
                self.take_bag(bag, things, None)?;
                if self.mission.world.passed_out()
                    || !matches!(self.mission.last, Some((Outcome::PickedUp(_), _)))
                {
                    return Ok(false);
                }
                if index + 1 < count {
                    let rest = PickupRest {
                        list: pending.clone(),
                        at: target,
                        offered_swap,
                        equip: None,
                    };
                    let again = self.heed_pickup(before, ignored, None, rest, true);
                    if let Some(again) = again {
                        return Ok(again);
                    }
                }
                continue;
            }
            pending.marks.remove(&row.item.id);
            let follow_up = index + 1 < count || gear.is_some();
            let mut remaining = row.marked;
            let stack = row.parts.clone();
            let edge = row.edge.as_ref().map(|&(dir, _)| dir);
            let id = row.item.id;
            let equip = gear.map(|key| Equip { id, key });
            // The selection without what the bag holds by now.
            let rest = |world: &World, list: &PickupMenu, remaining: u32| {
                let mut list = list.clone();
                if remaining > 0 {
                    let mut parts = stack.iter();
                    let next = parts.find_map(|(at, ids)| still_there(world, edge, *at, ids).0);
                    list.marks.extend(next.map(|id| (id, remaining)));
                }
                PickupRest {
                    list,
                    at: target,
                    offered_swap,
                    equip,
                }
            };
            for (place, ids) in row.parts {
                let world = &self.mission.world;
                if remaining == 0 {
                    break;
                }
                if world.player() != here
                    || world.active_zone() != zone
                    || self.mission.phase.finished()
                    || self.mode != Mode::Move
                    || world.hp() == 0
                {
                    return Ok(false);
                }
                let before = (Look::new(world), world.elapsed_moves());
                if let Some((dir, preview)) = &row.edge {
                    let units = ids
                        .iter()
                        .map(|&id| preview.item_units(id))
                        .fold(0, u32::saturating_add);
                    let amount = remaining.min(units);
                    if amount == 0 || !(transfer::PANEL.available)(self) {
                        return Ok(false);
                    }
                    let deed = Deed::Text {
                        field: transfer::EDGE_PICKUP.into(),
                        text: format!("{} {amount}", super::step_key(*dir)),
                    };
                    let id = ids[0];
                    let number = transfer::item_row(id).context("unaddressable stack")?;
                    let step = match self.perform(&transfer::PANEL, number, deed) {
                        Ok(step) => step,
                        Err(_) if self.notice.is_some() => return Ok(false),
                        Err(err) => return Err(err),
                    };
                    if step != Step::Changed && !self.asks_about_transfers() {
                        return Ok(false);
                    }
                    let world = &self.mission.world;
                    let taken = units - still_there(world, edge, place, &ids).1;
                    remaining -= taken;
                    if follow_up || remaining > 0 {
                        let rest = rest(world, &pending, remaining);
                        let whole = taken == amount;
                        if let Some(again) = self.heed_pickup(before, ignored, gear, rest, whole) {
                            return Ok(again);
                        }
                    }
                    if let Some(key) = gear {
                        return self.equip_picked(id, key).map(|()| false);
                    }
                    continue;
                }
                let units = world.item_units(ids[0]);
                if units == 0 {
                    return Ok(false);
                }
                let amount = remaining.min(units.saturating_mul(ids.len() as u32));
                let selected = amount.div_ceil(units) as usize;
                let stack = if gear.is_none()
                    && matches!(place, Place::Ground(_))
                    && (transfer::PANEL.available)(self)
                {
                    let pile = &ids[..selected];
                    world
                        .pickup_material_preview(pile, amount)
                        .or_else(|| world.pile_refusal(pile, amount))
                } else {
                    None
                };
                if stack.is_some() && !world.pickup_groups(place).contains(&ids) {
                    return Ok(false);
                }
                match stack {
                    Some(Outcome::PickedUp(_)) if units == 1 => {
                        // Keep the recorded command for a group of separate ids.
                        let row = transfer::item_row(ids[0]).context("unaddressable stack")?;
                        let deed = Deed::Text {
                            field: transfer::MATERIAL_PICKUP.into(),
                            text: amount.to_string(),
                        };
                        let step = self.perform(&transfer::PANEL, row, deed)?;
                        if step != Step::Changed && !self.asks_about_transfers() {
                            return Ok(false);
                        }
                        let world = &self.mission.world;
                        let taken = ids.len() as u32 - still_there(world, edge, place, &ids).1;
                        remaining -= taken;
                        if follow_up || remaining > 0 {
                            let rest = rest(world, &pending, remaining);
                            let whole = taken == amount;
                            let again = self.heed_pickup(before, ignored, gear, rest, whole);
                            if let Some(again) = again {
                                return Ok(again);
                            }
                        }
                        continue;
                    }
                    Some(Outcome::NoStorage | Outcome::TooHeavy) => {
                        self.ask_pickup_capacity(
                            ids[0],
                            remaining,
                            &mut pending,
                            target,
                            offered_swap,
                            Batch::Materials(amount),
                        );
                        return Ok(false);
                    }
                    _ => {}
                }
                if matches!(place, Place::Hold { .. }) || remaining % units != 0 {
                    // The transfer action already handles split charges and
                    // cargo, keeping their contents and ids through a reload.
                    let id = *ids.last().unwrap();
                    let groups = match asks {
                        true => world.pickup_groups(place),
                        false => world.place_groups(place),
                    };
                    let group = groups.into_iter().find(|g| g.first() == ids.first());
                    if group.as_ref() != Some(&ids) || !(transfer::PANEL.available)(self) {
                        return Ok(false);
                    }
                    let deed = Deed::Text {
                        field: if asks { transfer::LIST_PICKUP } else { "move" }.into(),
                        text: if asks {
                            amount.to_string()
                        } else {
                            format!("{amount} b")
                        },
                    };
                    let (_, held) = still_there(world, edge, place, &ids);
                    let number = transfer::item_row(ids[0]).context("unaddressable stack")?;
                    if let Err(err) = self.perform(&transfer::PANEL, number, deed) {
                        if self.notice.is_some() {
                            return Ok(false);
                        }
                        return Err(err);
                    }
                    let world = &self.mission.world;
                    let taken = if asks {
                        held - still_there(world, edge, place, &ids).1
                    } else {
                        amount
                    };
                    remaining -= taken;
                    if follow_up || remaining > 0 {
                        let rest = rest(world, &pending, remaining);
                        let whole = taken == amount;
                        if let Some(again) = self.heed_pickup(before, ignored, gear, rest, whole) {
                            return Ok(again);
                        }
                    }
                    if let Some(key) = gear {
                        return self.equip_picked(id, key).map(|()| false);
                    }
                } else {
                    for id in ids {
                        if remaining == 0 {
                            break;
                        }
                        let world = &self.mission.world;
                        if world.hp() == 0
                            || world.player() != here
                            || world.active_zone() != zone
                            || world.item_units(id) != units
                            || world
                                .instance(id)
                                .and_then(|it| it.position)
                                .map(Place::Ground)
                                != Some(place)
                            || self.mission.phase.finished()
                            || self.mode != Mode::Move
                        {
                            return Ok(false);
                        }
                        if gear.is_none()
                            && self.ask_pickup_capacity(
                                id,
                                remaining,
                                &mut pending,
                                target,
                                offered_swap,
                                Batch::Single,
                            )
                        {
                            return Ok(false);
                        }
                        let world = &self.mission.world;
                        let before = (Look::new(world), world.elapsed_moves());
                        self.mode = Mode::Nearby;
                        self.menu.id = Some(id);
                        self.request_item('.', Action::Pickup(id))?;
                        let slept = self.settle()?;
                        if slept
                            || self.mode != Mode::Move
                            || self.mission.phase.finished()
                            || !matches!(self.mission.last, Some((Outcome::PickedUp(_), _)))
                        {
                            return Ok(false);
                        }
                        remaining -= units;
                        if follow_up || remaining > 0 {
                            let rest = rest(&self.mission.world, &pending, remaining);
                            let again = self.heed_pickup(before, ignored, gear, rest, true);
                            if let Some(again) = again {
                                return Ok(again);
                            }
                        }
                        if let Some(key) = gear {
                            return self.equip_picked(id, key).map(|()| false);
                        }
                    }
                }
            }
        }
        Ok(false)
    }

    fn refuse_gear(&mut self, key: char) {
        let (ko, en) = if key == 'W' {
            ("이 물품은 착용할 수 없습니다.", "You can't wear that item.")
        } else {
            (
                "이 물품은 손에 들 수 없습니다.",
                "You can't wield that item.",
            )
        };
        self.notice = Some(Notice::Kept(Message::new(Tone::Warn, ko, en)));
    }

    /// Take a bag and the things around it in one move. More of them than one
    /// record holds stay where they are, and the log says so.
    fn take_bag(&mut self, bag: u64, things: &[(u64, u32)], gear: Option<char>) -> Result<()> {
        let row = transfer::item_row(bag).context("unaddressable bag")?;
        let mut now = things.len();
        let deed = loop {
            match self.bag_pickup(&things[..now], gear) {
                Some(deed) => break deed,
                None => now /= 2,
            }
        };
        self.perform(&transfer::PANEL, row, deed)?;
        if now < things.len() {
            let left = things[now..].iter().map(|&(_, units)| units);
            self.observe_message(left_behind(left.fold(0, u32::saturating_add), None));
        }
        Ok(())
    }

    /// BN `item::obtain`: the chosen item leaves the ground first. The
    /// history has the two commands of a pickup and of what follows. BN gives
    /// the moves of the pickup back. False if a question or an event came
    /// between them.
    fn take_from_ground(&mut self, id: u64) -> Result<bool> {
        let slept = if hand_reach(&self.mission.world) {
            self.reach_for(id, PickupGear::Use)?
        } else {
            self.cancel();
            self.mode = Mode::Nearby;
            self.menu.id = Some(id);
            self.request_item('.', Action::Pickup(id))?;
            self.settle()?
        };
        let taken = |outcome: &Outcome| {
            matches!(
                outcome,
                Outcome::PickedUp(_) | Outcome::Wielded(_) | Outcome::Worn(_)
            )
        };
        Ok(!slept
            && self.mode == Mode::Move
            && !self.mission.phase.finished()
            && self.mission.last.as_ref().is_some_and(|(it, _)| taken(it))
            && self
                .mission
                .world
                .instance(id)
                .is_some_and(|it| it.position.is_none()))
    }

    /// The `w` of BN for what lies in reach, also in the cargo of a vehicle.
    pub(in crate::controls) fn wield_from_ground(&mut self, id: u64) -> Result<()> {
        let world = &self.mission.world;
        if hand_reach(world) {
            // A drink in the hands first needs another place.
            let next = look::Next::Hold(id);
            let change = world.pickup_equip_preview(id, PickupGear::Hold);
            let full = change == Outcome::NoStorage;
            if !self.ask_to_dispose(next.clone())
                && !(full && self.ask_without_room(next.clone()))
                && !self.ask_to_draw(id, next)
            {
                self.reach_for(id, PickupGear::Hold)?;
            }
            return Ok(());
        }
        // Without room in the bag it goes straight into the empty hands.
        let stays = !matches!(
            world.pickup_preview(id),
            Outcome::PickedUp(_) | Outcome::Wielded(_)
        );
        if world.in_wave(crt_core::gates::ITEMS_WIELD_ANY)
            && stays
            && matches!(
                world.pickup_equip_preview(id, PickupGear::Wield),
                Outcome::Wielded(_)
            )
        {
            self.cancel();
            self.mode = Mode::Nearby;
            self.menu.id = Some(id);
            self.request_item('x', Action::EquipPickup(id, PickupGear::Wield))?;
            self.settle()?;
            return Ok(());
        }
        if self.take_from_ground(id)? && self.mission.world.weapon_instance() != Some(id) {
            self.equip_picked(id, 'w')?;
        }
        Ok(())
    }

    pub(super) fn use_from_ground(&mut self, id: u64) -> Result<()> {
        // Nobody lifts an autoclave: BN uses it where it stands.
        let fixed = self.mission.world.tool_uses();
        if fixed.iter().any(|it| it.item == id) || self.take_from_ground(id)? {
            self.activate_item(id)?;
        }
        Ok(())
    }

    fn equip_picked(&mut self, id: u64, key: char) -> Result<()> {
        let world = &self.mission.world;
        let change = match key {
            'w' => world.wield_change(id),
            _ => world.dress_change(id),
        };
        if !self.mission.phase.finished()
            && self.mode == Mode::Move
            && matches!(
                (key, change),
                ('w', Outcome::Wielded(_)) | ('W', Outcome::Worn(_))
            )
        {
            let (key, action) = match change == world.gear_change(id) {
                true => ('e', Action::ToggleInstance(id)),
                false if key == 'w' => ('x', Action::Wield(id)),
                false => ('&', Action::Wear(id)),
            };
            self.mode = Mode::Carried;
            self.menu.id = Some(id);
            self.request_item(key, action)?;
            self.settle()?;
        }
        Ok(())
    }
}
