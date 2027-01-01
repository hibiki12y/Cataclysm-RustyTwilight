//! The look screen as list data. It shows what `World::gaze` shows and names
//! it. Which rows exist never depends on the language.
mod edges;
mod harvest;
pub(crate) mod sheet;
pub(crate) use edges::VisibleEdges;

use std::collections::BTreeMap;

use crt_core::{
    look_verdict, Beside, Condition, Described, EdgeCreature, EdgeSquare, EdgeSubject, FieldKind,
    Figure, FigureKind, Gaze, ItemInstance, Pace, PeekBlock, Point, Subject, Verdict, World,
    Wreckage,
};

use super::{
    panels::{wrap, ListPanel, PanelRow},
    scene::MapWindow,
    Language, View,
};
use crate::{
    controls::{
        look::{place, Key, LIST_ITEMS, PANEL},
        MapCursor, PanelMenu, Session,
    },
    mission::Mission,
};

/// Columns of a text on a detail page.
const WIDTH: usize = 50;

/// A language-independent line number, displayed cells and longer description.
type SquareLine = (u8, Vec<String>, String);

/// The list can point only at a visible, filtered row. The reticle is
/// independent of the real cursor, which would accept movement and clicks.
#[derive(Clone, Debug, PartialEq, serde::Serialize)]
pub(crate) struct NearbyPreview {
    pub at: Option<Point>,
    pub categories: bool,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub high_priority: bool,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub low_priority: bool,
}

pub(super) fn nearby_preview(
    game: &Session,
    menu: &PanelMenu,
    selected: Option<u64>,
    item_tab: bool,
) -> Option<NearbyPreview> {
    let window = MapWindow::for_mission(&game.mission)?;
    let at = selected
        .and_then(Key::read)
        .and_then(|key| match key.nearby_edge() {
            Some(pos) => window.margin(pos, &game.mission),
            None => {
                let mut at = place(&game.mission.world, key)?;
                window.translate(&mut at);
                Some(at)
            }
        });
    Some(NearbyPreview {
        at,
        categories: item_tab && menu.nearby_categories,
        high_priority: item_tab && !game.scenario_controls.nearby_high.is_empty(),
        low_priority: item_tab && !game.scenario_controls.nearby_low.is_empty(),
    })
}

fn direction_name(language: Language, bearing: Option<crt_core::Direction>) -> &'static str {
    use crt_core::Direction::*;
    let (ko, en) = match bearing {
        None => ("", ""),
        Some(North) => ("북", "N"),
        Some(NorthEast) => ("북동", "NE"),
        Some(East) => ("동", "E"),
        Some(SouthEast) => ("남동", "SE"),
        Some(South) => ("남", "S"),
        Some(SouthWest) => ("남서", "SW"),
        Some(West) => ("서", "W"),
        Some(NorthWest) => ("북서", "NW"),
    };
    language.text(ko, en)
}

fn condition_name(language: Language, condition: Condition) -> &'static str {
    let (ko, en) = match condition {
        Condition::Fine => ("멀쩡해 보임", "fine"),
        Condition::Uninjured => ("부상을 입지 않음", "uninjured"),
        Condition::Light => ("경미한 부상을 입음", "lightly injured"),
        Condition::Moderate => ("상당한 부상을 입음", "moderately injured"),
        Condition::Heavy => ("심한 부상을 입음", "heavily injured"),
        Condition::Severe => ("극심한 부상을 입음", "severely injured"),
        Condition::NearlyDead => ("사망 직전", "nearly dead"),
    };
    language.text(ko, en)
}

fn pace_name(language: Language, pace: Pace) -> &'static str {
    let (ko, en) = match pace {
        Pace::Immobile => ("움직이지 못함", "immobile"),
        Pace::Unknown => ("알 수 없음", "a creature"),
        Pace::MuchFaster => ("훨씬 빠름", "much faster than you"),
        Pace::Faster => ("빠름", "faster than you"),
        Pace::SlightlyFaster => ("조금 빠름", "slightly faster than you"),
        Pace::Equal => ("비슷함", "about as fast as you"),
        Pace::SlightlySlower => ("조금 느림", "slightly slower than you"),
        Pace::Slower => ("느림", "slower than you"),
        Pace::MuchSlower => ("훨씬 느림", "much slower than you"),
        Pace::Barely => ("거의 움직이지 않음", "barely moving"),
    };
    language.text(ko, en)
}

fn wreckage_name(language: Language, state: Wreckage) -> &'static str {
    let (ko, en) = match state {
        Wreckage::Perfect => ("완벽함", "perfect"),
        Wreckage::LikeNew => ("새 것 같음", "like new"),
        Wreckage::Dented => ("찌그러진", "dented"),
        Wreckage::Battered => ("너덜너덜", "battered"),
        Wreckage::Wrecked => ("심하게 망가진", "wrecked"),
        Wreckage::Destroyed => ("박살난", "destroyed"),
    };
    language.text(ko, en)
}

/// BN `to_string_approx`: whole days, hours, minutes or seconds with a hedge.
pub(super) fn approx(language: Language, seconds: i64) -> String {
    let clipped = |seconds: i64| {
        let (n, ko, en) = match seconds {
            86_400.. => (seconds / 86_400, "일", "day"),
            3600.. => (seconds / 3600, "시간", "hour"),
            60.. => (seconds / 60, "분", "minute"),
            _ => (seconds, "초", "second"),
        };
        let plural = if n == 1 { "" } else { "s" };
        language
            .text(&format!("{n}{ko}"), &format!("{n} {en}{plural}"))
            .to_owned()
    };
    let (divider, vicinity) = if seconds > 86_400 {
        (86_400, 7200)
    } else if seconds > 3600 {
        (3600, 300)
    } else {
        (0, 0)
    };
    let about = |s| {
        let t = clipped(s);
        language
            .text(&format!("약 {t}"), &format!("about {t}"))
            .to_owned()
    };
    if divider == 0 {
        return about(seconds);
    }
    let rest = seconds % divider;
    if rest >= divider - vicinity {
        about(seconds + divider)
    } else if rest <= vicinity {
        about(seconds)
    } else if rest < divider / 2 {
        let t = clipped(seconds);
        language
            .text(&format!("{t} 넘게"), &format!("more than {t}"))
            .to_owned()
    } else {
        let t = clipped(seconds + divider);
        language
            .text(&format!("{t} 미만"), &format!("less than {t}"))
            .to_owned()
    }
}

/// Only a visible fire in a container can be evaluated. A neighboring
/// square carries its own signed age, never a position on the current map.
pub(crate) fn contained_fire(
    language: Language,
    cell: crt_core::Cell<'_>,
    field: Option<(FieldKind, u8)>,
    age: Option<i64>,
    survival: u8,
) -> Option<String> {
    let (FieldKind::Fire, level) = field? else {
        return None;
    };
    if level == 0
        || !(cell.terrain.flags.contains("FIRE_CONTAINER")
            || cell
                .furniture
                .is_some_and(|f| f.flags.contains("FIRE_CONTAINER")))
    {
        return None;
    }
    Some(fire_text(language, level, age?, survival))
}

/// BN `get_fire_fuel_string`, for a fire in a `FIRE_CONTAINER`.
pub(crate) fn fire_text(language: Language, intensity: u8, age: i64, survival: u8) -> String {
    let tr = |ko: &str, en: &str| language.text(ko, en).to_owned();
    let head = tr("여기에 불이 있습니다. ", "There is a fire here. ");
    if intensity > 1 {
        return head
            + &tr(
                "너무 큰 탓에 정확히 얼마동안 지속될지 추정할 수 없습니다.",
                "It's too big and unpredictable to evaluate how long it will last.",
            );
    }
    let skill = i64::from(5u8.saturating_sub(survival));
    let span = |rest: i64| {
        let low = approx(language, rest - rest * skill / 5);
        let high = approx(language, rest + rest * skill / 5);
        (low.clone() == high, low, high)
    };
    let body = if age >= 0 {
        if skill >= 4 {
            tr(
                "연료를 더 투입하지 않으면 곧 꺼질 것입니다.",
                "It's going to go out soon without extra fuel.",
            )
        } else {
            let (one, low, high) = span(30 * 60 - age);
            if one {
                tr(
                    &format!("땔감 없이 {low} 더 탈 수 있지만 먼저 꺼질 수도 있습니다."),
                    &format!("Without extra fuel it might burn yet for maybe {low}, but might also go out sooner."),
                )
            } else {
                tr(
                    &format!("땔감 없이 {low}에서 {high} 더 탈 수 있지만 먼저 꺼질 수도 있습니다."),
                    &format!("Without extra fuel it might burn yet for between {low} to {high}, but might also go out sooner."),
                )
            }
        }
    } else {
        let rest = 30 * 60 - age;
        if skill >= 4 {
            if rest <= 3600 {
                tr(
                    "연료를 더 투입하지 않아도 꽤 오랫동안 계속 타오를 것 같습니다.",
                    "It's quite decent and looks like it'll burn for a bit without extra fuel.",
                )
            } else if rest <= 3 * 3600 {
                tr(
                    "불길이 거센 덕분에, 대략 몇 시간 정도는 연료를 더 투입하지 않아도 계속 타오를 것 같습니다.",
                    "It looks solid, and will burn for a few hours without extra fuel.",
                )
            } else {
                tr("연료가 충분한 덕분에, 대략 반나절 정도는 연료를 더 투입하지 않아도 계속 타오를 것 같습니다.", "It's very well supplied and even without extra fuel might burn for at least a part of a day.")
            }
        } else {
            let (one, low, high) = span(rest);
            if one {
                tr(
                    &format!("땔감 없이 {low} 동안 탑니다."),
                    &format!("Without extra fuel it will burn for about {low}."),
                )
            } else {
                tr(
                    &format!("땔감 없이 {low}에서 {high} 동안 탑니다."),
                    &format!("Without extra fuel it will burn for between {low} to {high}."),
                )
            }
        }
    };
    head + &body
}

/// Items of one name and condition in view.
struct Group {
    key: (crt_core::Item, String, u8),
    members: Vec<(ItemInstance, u16, Option<crt_core::Direction>)>,
    /// Where the first member stands in the search around the eyes.
    order: usize,
}

/// One physical representative per visible square. Several items stacked
/// together count toward the quantity, but share one left/right stop.
struct ItemPlace {
    item: ItemInstance,
    distance: u16,
    bearing: Option<crt_core::Direction>,
    count: u32,
}

struct Look<'w, 'a> {
    view: View,
    mission: &'w Mission<'a>,
    gaze: Gaze<'w, 'a>,
}

impl<'w, 'a> Look<'w, 'a> {
    fn world(&self) -> &'w World<'a> {
        &self.mission.world
    }

    fn description(&self, kind: Described, id: &str) -> String {
        self.view
            .language
            .catalog_description(self.world().map().catalog(), kind, id)
            .unwrap_or_default()
    }

    fn item_description(&self, it: ItemInstance) -> String {
        let lang = self.view.language;
        lang.item_description(self.mission, self.world(), it)
            .unwrap_or_default()
    }

    fn tr<'t>(&self, ko: &'t str, en: &'t str) -> &'t str {
        self.view.language.text(ko, en)
    }

    fn damage(&self, it: ItemInstance) -> u8 {
        let world = self.world();
        world.weapon_condition(it.id).map_or_else(
            || {
                let profile = world.armor_profile(it.kind);
                let damage = world.armor_damage(it.id);
                profile.zip(damage).map_or(0, |(p, d)| p.damage_level(d))
            },
            |c| c.level,
        )
    }

    fn name(&self, it: ItemInstance) -> String {
        self.view.instance_name(self.mission, it).to_string()
    }

    fn wear(&self, level: u8) -> String {
        if level == 0 {
            String::new()
        } else {
            format!(" {} {level}", self.tr("손상", "wear"))
        }
    }

    /// BN `item::count`: the charges of what counts by charges, else one.
    fn count(&self, it: ItemInstance) -> u32 {
        self.world()
            .pack_charges(it.id)
            .map_or(1, |n| u32::from(n).max(1))
    }

    /// A stable key without translation, so the rows match in both languages.
    fn key(&self, it: ItemInstance) -> (crt_core::Item, String, u8) {
        let plain = self.world().item_id(it.kind);
        let name = self.view.own_name(self.world(), it.id, plain).to_string();
        (it.kind, name, self.damage(it))
    }

    fn groups(&self) -> Vec<Group> {
        let world = self.world();
        let mut groups: Vec<Group> = Vec::new();
        for (order, s) in world.items_in_view(&self.gaze).into_iter().enumerate() {
            let Subject::Item(it) = s.what else { continue };
            let key = self.key(it);
            let member = (it, s.distance, s.bearing);
            match groups.iter_mut().find(|g| g.key == key) {
                Some(group) => group.members.push(member),
                None => groups.push(Group {
                    key,
                    members: vec![member],
                    order,
                }),
            }
        }
        groups
    }

    /// Preserve the survey's nearest-first order, including its tie breaks.
    /// Both the V row and the Places page must point to the same copies.
    fn group_places(&self, group: &Group) -> Vec<ItemPlace> {
        let mut places = Vec::new();
        let mut indices = BTreeMap::new();
        for &(item, distance, bearing) in &group.members {
            let Some(at) = item.position else { continue };
            let index = *indices.entry(at).or_insert_with(|| {
                places.push(ItemPlace {
                    item,
                    distance,
                    bearing,
                    count: 0,
                });
                places.len() - 1
            });
            places[index].count += self.count(item);
        }
        places
    }

    fn whereabouts(&self, distance: u16, bearing: Option<crt_core::Direction>) -> String {
        if distance == 0 && bearing.is_none() {
            return self.tr("여기", "here").to_owned();
        }
        format!(
            "{distance}  {}",
            direction_name(self.view.language, bearing)
        )
        .trim_end()
        .to_owned()
    }

    fn item_row(&self, it: ItemInstance, cells: Vec<String>) -> PanelRow {
        let id = self.world().item_id(it.kind);
        let mut row = PanelRow::new(Key::Item(it.id).id(), cells);
        row.detail = self.item_description(it);
        row.terms = vec![id.to_owned()];
        row
    }

    fn creature_row(&self, m: &crt_core::Monster<'a>, mut cells: Vec<String>) -> PanelRow {
        let look = self.world().monster_look(&self.gaze, m);
        let language = self.view.language;
        cells.insert(2, condition_name(language, look.condition).to_owned());
        let mut row = PanelRow::new(Key::Monster(self.world().monster_row_id(m)).id(), cells);
        row.detail = self.description(Described::Monster, m.kind.id());
        row.terms = vec![m.kind.id().to_owned()];
        row
    }

    fn name_of_monster(&self, m: &crt_core::Monster<'_>) -> String {
        self.view.live_monster(self.mission, m).2.to_owned()
    }

    fn resident_row(&self, key: Key, npc: &crt_core::community::Npc, place: String) -> PanelRow {
        let mood = if self.world().inattentive() {
            self.tr("사람", "Human")
        } else if npc.hostile {
            self.tr("적대적", "Hostile")
        } else if self.world().is_player_ally(npc.id) {
            self.tr("동료", "Ally")
        } else {
            self.tr("무시", "Ignoring")
        };
        let name = self.view.inspected_resident(self.mission, &npc.name);
        let mut row = PanelRow::new(
            key.id(),
            [
                self.tr("생물", "Creature").to_owned(),
                name.to_owned(),
                mood.to_owned(),
                place,
            ],
        );
        if self.mission.scenario_world() {
            row.detail = super::community::describe_resident(self.world(), npc, self.view.language);
        }
        row
    }

    /// The neighbor's local coordinates are never passed to monster_look:
    /// a square at those coordinates in this area can be entirely unrelated.
    fn edge_row(&self, sighting: &EdgeCreature) -> PanelRow {
        let place = self.whereabouts(sighting.distance, sighting.bearing);
        match sighting.subject {
            EdgeSubject::Monster { monster, .. } => {
                let condition = if self.world().inattentive() {
                    Condition::Fine
                } else {
                    crt_core::look_condition(monster.hp, monster.max_hp())
                };
                let language = self.view.language;
                let mut row = PanelRow::new(
                    Key::EdgeMonster(sighting.at).id(),
                    [
                        self.tr("생물", "Creature").to_owned(),
                        self.name_of_monster(monster),
                        condition_name(language, condition).to_owned(),
                        place,
                    ],
                );
                let id = monster.kind.id();
                row.detail = self.description(Described::Monster, id);
                row.terms = vec![id.to_owned()];
                row
            }
            EdgeSubject::Resident(npc) => self.resident_row(Key::EdgeNpc(sighting.at), npc, place),
        }
    }

    /// Resolve the same category label for local inventory records and
    /// distant item types. Distance sorting never needs the loot catalog.
    fn item_group_label(
        &self,
        by_category: bool,
        group: impl FnOnce() -> Option<(&'w str, &'w str)>,
    ) -> (&'w str, &'w str) {
        if !by_category {
            return ("", self.tr("물품", "Item"));
        }
        group()
            .map(|(id, source)| (id, self.view.language.inventory_category_label(id, source)))
            .unwrap_or(("other", self.tr("기타", "Other")))
    }

    /// The list of everything in view.
    fn everything(&self, edges: VisibleEdges, menu: &PanelMenu, list: &mut ListPanel) {
        let world = self.world();
        let by_category = menu.nearby_categories;
        let mut creatures = Vec::new();
        for s in world.creatures_in_view(&self.gaze) {
            let place = self.whereabouts(s.distance, s.bearing);
            let row = match s.what {
                Subject::Monster(m) => self.creature_row(
                    m,
                    vec![
                        self.tr("생물", "Creature").to_owned(),
                        self.name_of_monster(m),
                        place,
                    ],
                ),
                Subject::Npc(n) => self.resident_row(Key::Npc(n.id), n, place),
                _ => continue,
            };
            creatures.push((
                (
                    s.rank,
                    s.distance,
                    i32::from(s.at.y),
                    i32::from(s.at.x),
                    s.id,
                ),
                row,
            ));
        }
        for s in edges.creatures {
            let row = self.edge_row(s);
            creatures.push((
                (
                    s.rank,
                    s.distance,
                    i32::from(s.at[1]),
                    i32::from(s.at[0]),
                    row.id,
                ),
                row,
            ));
        }
        if !edges.creatures.is_empty() {
            creatures.sort_by_key(|(order, _)| *order);
        }
        let mut rows: Vec<_> = creatures.into_iter().map(|(_, row)| row).collect();
        let edges::ObjectRows {
            mut vehicles,
            mut things,
        } = self.edge_objects(edges.squares, by_category);
        for s in world.vehicles_in_view(&self.gaze) {
            let Subject::Vehicle(v) = s.what else {
                continue;
            };
            let cells = [
                self.tr("차량", "Vehicle").to_owned(),
                self.view.language.vehicle_name(world, v).into_owned(),
                String::new(),
                self.whereabouts(s.distance, s.bearing),
            ];
            let mut row = PanelRow::new(Key::Vehicle(v.id, s.at).id(), cells);
            row.terms = vec![self.view.language.vehicle_model(world, v).to_owned()];
            vehicles.push(((s.distance, v.prototype.as_str(), v.id), row));
        }
        vehicles.sort_by_key(|&(order, _)| order);
        rows.extend(vehicles.into_iter().map(|(_, row)| row));
        // Corpses are items in BN, so they stand among them.
        let catalog = world.map().catalog();
        for (order, s) in world.items_in_view(&self.gaze).into_iter().enumerate() {
            if let Subject::Body(body) = s.what {
                let state = self.body_state(body.pulped, body.revive_at.is_some());
                let name = self
                    .view
                    .language
                    .monster_name_by_id(catalog, &body.monster);
                let cells = vec![
                    self.tr("시체", "Corpse").to_owned(),
                    self.body_label(name, state),
                    String::new(),
                    self.whereabouts(s.distance, s.bearing),
                ];
                things.push((
                    "corpses",
                    self.local_order(s.at, order),
                    self.body_row(body.slot, &body.monster, state, cells),
                ));
            }
        }
        for group in self.groups() {
            let places = self.group_places(&group);
            let first = places[0].item;
            let total: u32 = places.iter().map(|place| place.count).sum();
            let page = if menu.id == LIST_ITEMS.id {
                places
                    .iter()
                    .position(|place| menu.row == Some(Key::Item(place.item.id).id()))
            } else {
                None
            };
            let index = page.unwrap_or_default();
            let active = &places[index];
            let mut count = if total > 1 {
                format!("×{total}")
            } else {
                String::new()
            };
            let n = places.len();
            if n > 1 {
                count.push_str(self.tr(&format!(" ({n}칸)"), &format!(" ({n} squares)")));
            }
            let (category, label) =
                self.item_group_label(by_category, || world.inventory_group_for_kind(first.kind));
            let cells = vec![
                label.to_owned(),
                self.name(active.item) + &self.wear(group.key.2),
                count,
                self.whereabouts(active.distance, active.bearing),
            ];
            let mut row = self.item_row(active.item, cells);
            if n > 1 && menu.id == LIST_ITEMS.id {
                // A location change must not hide the group when the user
                // filtered on the previous bearing, count or an item name.
                row.terms.push(std::mem::take(&mut row.cells[2]));
                for (i, place) in places.iter().enumerate() {
                    let amount = format!("[{}/{n}] ×{}/{total}", i + 1, place.count);
                    if index == i {
                        row.cells[2] = amount;
                    } else {
                        row.terms.push(amount);
                    }
                    row.terms
                        .push(self.whereabouts(place.distance, place.bearing));
                    row.terms.push(self.name(place.item));
                }
                if page.is_some() {
                    let id = |p: &ItemPlace| Key::Item(p.item.id).id();
                    list.nearby_locations = [
                        index.checked_sub(1).map(|i| id(&places[i])),
                        places.get(index + 1).map(id),
                    ];
                }
            }
            // Keep the sort anchored at the nearest location while the
            // selected physical id and map reticle follow the active one.
            let at = first.position.expect("item in view");
            things.push((category, self.local_order(at, group.order), row));
        }
        // Keep the original distance order within each category. Never
        // sort by translated names, as that would change the selected id.
        things.sort_by_key(|&(category, order, _)| (by_category.then_some(category), order));
        rows.extend(things.into_iter().map(|(_, _, row)| row));
        list.rows = rows;
    }

    fn body_state(&self, pulped: bool, revivable: bool) -> Option<&str> {
        if pulped {
            Some(self.tr("파괴됨", "pulped"))
        } else if revivable {
            Some(self.tr("부활 가능", "revivable"))
        } else {
            None
        }
    }

    fn body_label(&self, name: &str, state: Option<&str>) -> String {
        match state {
            Some(state) => format!("{name} ({state})"),
            None => name.to_owned(),
        }
    }

    fn body_row(
        &self,
        slot: usize,
        monster: &str,
        state: Option<&str>,
        cells: Vec<String>,
    ) -> PanelRow {
        let mut row = PanelRow::new(Key::Body(slot).id(), cells);
        let desc = self.description(Described::Monster, monster);
        row.detail = match state {
            Some(state) if desc.is_empty() => state.to_owned(),
            Some(state) => format!("[{state}] {desc}"),
            None => desc,
        };
        row.terms = vec![monster.to_owned()];
        if let Some(state) = state {
            row.terms.push(state.to_owned());
        }
        row
    }

    fn places(&self, id: u64) -> Vec<PanelRow> {
        let Some(group) = self
            .groups()
            .into_iter()
            .find(|g| g.members.iter().any(|m| m.0.id == id))
        else {
            return Vec::new();
        };
        let mut rows = Vec::new();
        for place in self.group_places(&group) {
            let it = place.item;
            let cells = vec![
                self.name(it) + &self.wear(group.key.2),
                format!("×{}", place.count),
                self.whereabouts(place.distance, place.bearing),
            ];
            rows.push(self.item_row(it, cells));
        }
        rows
    }

    fn ground(&self, terrain: &crt_core::Definition) -> (String, String) {
        (
            self.view.ground_name(terrain).to_owned(),
            self.description(Described::Terrain, &terrain.id),
        )
    }

    /// The letter of the square and its place in `World::remembered_kinds`.
    fn unseen(&self, memory: Option<(char, u16)>) -> SquareLine {
        let name = memory.map_or_else(String::new, |(glyph, kind)| {
            let kind = View::memory_top(self.world(), kind);
            self.view.memory_text(" ", glyph, kind)
        });
        let message = self.tr("보이지 않는 칸입니다.", "This square is out of sight.");
        (0, vec![message.to_owned(), name], String::new())
    }

    fn move_cost_text(&self, cost: Option<u16>) -> String {
        cost.map_or_else(
            || self.tr("지나갈 수 없음", "Impassable").to_owned(),
            |cost| {
                let moves = u32::from(cost) * 50;
                format!("{} {moves}", self.tr("이동력 소모:", "Move cost:"))
            },
        )
    }

    fn surface(&self, cell: crt_core::Cell<'_>, cost: String) -> Vec<SquareLine> {
        let (name, detail) = self.ground(cell.terrain);
        let mut lines = vec![(
            0,
            vec![self.tr("지형", "Terrain").to_owned(), name, cost],
            detail,
        )];
        if let Some(furniture) = cell.furniture {
            lines.push((
                1,
                vec![
                    self.tr("가구", "Furniture").to_owned(),
                    self.view.ground_name(furniture).to_owned(),
                ],
                self.description(Described::Furniture, &furniture.id),
            ));
        }
        lines
    }

    /// The names and texts of the single things of a seen square.
    fn lines(&self, at: Point) -> Vec<SquareLine> {
        let world = self.world();
        let Some(cell) = world.map().at(at) else {
            return Vec::new();
        };
        let tr = |ko: &str, en: &str| self.view.language.text(ko, en).to_owned();
        if !self.gaze.sees(at) {
            if world.senses_enabled() {
                let memory = world.remembered(at);
                return vec![self.unseen(memory.map(|g| (g, world.remembered_kind(at))))];
            }
            let (name, detail) = self.ground(cell.terrain);
            let cells = vec![
                tr("보이지 않는 칸입니다.", "This square is out of sight."),
                name,
            ];
            return vec![(0, cells, detail)];
        }
        let mut lines = self.surface(cell, self.move_cost_text(world.look_cost(at)));
        let annotated = world.annotated_map();
        let written = world.written_sign(at).map(str::to_owned);
        if let Some(text) =
            written.or_else(|| Some(self.view.language.writing(annotated?.sign_at(at)?)))
        {
            let text = if world.illiterate() {
                "???".to_owned()
            } else {
                text
            };
            lines.push((2, vec![tr("표지판", "Sign:"), text.clone()], text));
        }
        let mut fields: Vec<_> = world.fields_at(at).collect();
        fields.sort_unstable();
        // BN `print_fields_info` asks `get_fire_fuel_string` for a fire in a
        // pit, which is empty without a fire container.
        let bare_pit = matches!(cell.terrain.id.as_str(), "t_pit" | "t_pit_shallow")
            && !cell.terrain.flags.contains("FIRE_CONTAINER")
            && !cell
                .furniture
                .is_some_and(|f| f.flags.contains("FIRE_CONTAINER"));
        fields.retain(|&(kind, _)| kind != FieldKind::Fire || !bare_pit);
        for (kind, level) in fields {
            let age = (kind == FieldKind::Fire)
                .then(|| world.signed_field_age_at(at, kind))
                .flatten();
            lines.push(self.field_line(cell, kind, level, age));
        }
        if let Some(trap) = self.gaze.known_trap(at) {
            lines.push(self.trap_line(trap));
        }
        // What the survivor wrote and painted there.
        if let Some(mark) = world.tile_mark(at) {
            if let Some(text) = self
                .view
                .language
                .paint_description(world, mark.paint_layers())
            {
                lines.push((4, vec![text.clone()], text));
            }
            if let Some(writing) = &mark.text {
                let head = tr("쓴 글", "Written:");
                lines.push((7, vec![head, writing.clone()], writing.clone()));
            }
        }
        if let Some(writing) = annotated.and_then(|map| map.graffiti_at(at)) {
            // BN swaps the two words, and so does this.
            let head = if cell.terrain.id == "t_grave_new" {
                tr("낙서", "Graffiti:")
            } else {
                tr("새긴 글", "Inscription:")
            };
            let text = self.view.language.writing(writing);
            lines.push((5, vec![head, text.clone()], text));
        }
        if self.gaze.senses_items(at) {
            let text = tr(
                "무언가 있지만 알아볼 수 없습니다.",
                "There is something, but you cannot tell what.",
            );
            lines.push((6, vec![text.clone()], text));
        }
        let below = self.gaze.openings().into_iter().find(|o| o.at == at);
        if let Some(below) = below {
            let name = self.view.lower_words(self.mission, &below);
            let floor = tr("아래층", "Below");
            lines.push((40, vec![floor, name.clone()], name));
        }
        lines
    }

    fn trap_line(&self, trap: &crt_core::Trap) -> SquareLine {
        let name = self.view.language.trap_name(trap).to_owned();
        (
            3,
            vec![self.tr("함정", "Trap").to_owned(), name.clone()],
            name,
        )
    }

    fn field_line(
        &self,
        cell: crt_core::Cell<'_>,
        kind: FieldKind,
        level: u8,
        age: Option<i64>,
    ) -> SquareLine {
        let world = self.world();
        let catalog = world.map().catalog();
        let tr = |ko: &str, en: &str| self.view.language.text(ko, en).to_owned();
        let name = if let Some((en, ctx)) = catalog.field_level_entry(kind.id(), level) {
            if let Some(found) = self.view.language.lookup_inline(en, ctx, None) {
                found.to_owned()
            } else {
                let korean = format!("{} {level}단계", Language::Ko.field_name(kind));
                tr(&korean, en)
            }
        } else {
            let korean = format!("{} {level}단계", Language::Ko.field_name(kind));
            tr(&korean, &format!("{kind:?} {level}"))
        };
        let detail = contained_fire(
            self.view.language,
            cell,
            Some((kind, level)),
            age,
            world.skill("survival"),
        )
        .unwrap_or_else(|| name.clone());
        let place = kind as usize;
        let line = u8::try_from(16 + place).unwrap_or(u8::MAX);
        (line, vec![tr("지대", "Field"), name], detail)
    }

    fn square_title(&self, from: Point, at: Point) -> String {
        if at == from {
            return self.tr("서 있는 칸", "Your square").to_owned();
        }
        let n = crt_core::look_distance(from, at);
        let way = direction_name(self.view.language, crt_core::look_bearing(from, at));
        let unit = if n == 1 { "square" } else { "squares" };
        self.tr(&format!("{way} {n}칸"), &format!("{n} {unit} {way}"))
            .to_owned()
    }

    /// A neighbor's local point or item slot may also exist in this area.
    /// Only use the filtered sight record and give every row a passive text key.
    fn edge_square_rows(&self, square: Option<EdgeSquare<'_>>) -> Vec<PanelRow> {
        let read_only = |(line, cells, detail): SquareLine| {
            let mut row = PanelRow::new(Key::Text(u16::from(line)).id(), cells);
            row.detail = detail;
            row.enabled = false;
            row
        };
        let (cell, objects) = match square {
            Some(EdgeSquare::Shown { cell, objects, .. }) => (cell, objects),
            Some(EdgeSquare::Memory { glyph, kind, .. }) => {
                return vec![read_only(self.unseen(Some((glyph, kind))))]
            }
            None => return vec![read_only(self.unseen(None))],
        };
        let world = self.world();
        let catalog = world.map().catalog();
        let language = self.view.language;
        let tr = |ko: &str, en: &str| language.text(ko, en).to_owned();
        // The visible vehicle marker does not tell us whether the mount is open.
        let cost = if objects.vehicle.is_some() {
            String::new()
        } else {
            let foam = matches!(objects.field, Some((FieldKind::Foamcrete, _)));
            self.move_cost_text(cell.move_cost().filter(|_| !foam))
        };
        let mut lines = self.surface(cell, cost);
        if let Some((kind, level)) = objects.field {
            lines.push(self.field_line(cell, kind, level, objects.fire_age));
        }
        if let Some(trap) = objects.trap {
            lines.push(self.trap_line(trap));
        }
        if let Some(kind) = objects.monster {
            let mut cells = vec![
                tr("생물", "Creature"),
                language.monster_name_by_id(catalog, kind.id()).to_owned(),
            ];
            if objects.burning {
                cells.push(tr("불붙음", "On fire"));
            }
            lines.push((8, cells, self.description(Described::Monster, kind.id())));
        }
        if let Some((id, hostile)) = objects.resident {
            let npc = world.npc(id);
            let name = if let Some(person) = npc {
                self.view
                    .inspected_resident(self.mission, &person.name)
                    .to_owned()
            } else if hostile {
                tr("적대적 생존자", "Hostile survivor")
            } else {
                tr("생존자", "Survivor")
            };
            let detail = npc
                .map(|n| super::community::describe_resident(world, n, language))
                .unwrap_or_default();
            lines.push((9, vec![tr("생물", "Creature"), name], detail));
        }
        if objects.vehicle.is_some() {
            lines.push((10, vec![tr("차량", "Vehicle")], String::new()));
        }
        if let Some((id, rises)) = objects.body {
            let mut cells = vec![
                tr("시체", "Corpse"),
                language.monster_name_by_id(catalog, id).to_owned(),
            ];
            if rises {
                cells.push(tr("되살아날 수 있음", "May revive"));
            }
            lines.push((11, cells, self.description(Described::Monster, id)));
        }
        if let Some(kind) = objects.item {
            let mut cells = vec![
                tr("물품", "Item"),
                language.item_name_of(world, kind).to_owned(),
            ];
            if objects.more_items {
                cells.push(tr("외 다른 물품", "and more"));
            }
            lines.push((
                12,
                cells,
                self.description(Described::Item, world.item_id(kind)),
            ));
        }
        lines.into_iter().map(read_only).collect()
    }

    fn edge_square(&self, at: [i16; 2], corner: &str) -> Option<ListPanel> {
        let maps = self.mission.scenario_maps()?;
        let window = MapWindow::for_mission(self.mission)?;
        let target = window.margin(at, self.mission)?;
        let eyes = self.gaze.from();
        let from = window.project([i16::try_from(eyes.x).ok()?, i16::try_from(eyes.y).ok()?])?;
        let title = self.square_title(from, target);
        let square = self
            .gaze
            .scenario_edges(maps)
            .into_iter()
            .find(|s| match s {
                EdgeSquare::Shown { at: pos, .. } | EdgeSquare::Memory { at: pos, .. } => {
                    *pos == at
                }
            });
        let mut list = ListPanel::new(PANEL.id, format!("{title}{corner}"));
        let lower = self
            .gaze
            .edge_openings(maps, square.as_slice())
            .pop()
            .map(|o| self.view.lower_words(self.mission, &o.opening));
        list.rows = self.edge_square_rows(square);
        if let Some(name) = lower {
            let mut row = PanelRow::new(
                Key::Text(40).id(),
                [self.tr("아래층", "Below").to_owned(), name],
            );
            row.enabled = false;
            list.rows.push(row);
        }
        Some(list)
    }

    /// A remembered square may provide a glyph, never a live description.
    /// An opening names only the visible creature and surfaces on its floor.
    fn opening_subjects(&self, cursor: MapCursor) -> (Vec<PanelRow>, Option<crt_core::Cell<'a>>) {
        if cursor.edge.is_some() || cursor.dz >= 0 {
            return (vec![], None);
        }
        let Some(below) =
            self.gaze.openings().into_iter().find(|opening| {
                opening.depth == cursor.dz.unsigned_abs() && opening.at == cursor.at
            })
        else {
            return (vec![], None);
        };
        let mut rows: Vec<_> = self
            .surface(below.cell, String::new())
            .into_iter()
            .map(|(line, cells, detail)| {
                let mut row = PanelRow::new(Key::Line(cursor.at, line).id(), cells);
                row.detail = detail;
                row
            })
            .collect();
        let label = self.tr("생물", "Creature");
        if let Some(creature) = &below.monster {
            let name = self.view.language.creature_name(self.world(), creature);
            let mut row = PanelRow::new(Key::Text(8).id(), [label, name]);
            row.detail = self.description(Described::Monster, creature.kind.id());
            rows.push(row);
        }
        if let Some(person) = below.resident {
            let name = self.view.inspected_resident(self.mission, &person.name);
            let mut row = PanelRow::new(Key::Text(9).id(), [label, name]);
            if let Some(npc) = self.world().npc(person.id) {
                row.detail =
                    super::community::describe_resident(self.world(), npc, self.view.language);
            }
            rows.push(row);
        }
        (rows, Some(below.cell))
    }

    /// BN's extended description defaults to a visible creature, then
    /// furniture and finally terrain. A memory never supplies live details.
    fn extended_description(&self, cursor: MapCursor) -> ListPanel {
        let (rows, visible_cell) = if cursor.dz != 0 {
            self.opening_subjects(cursor)
        } else if let Some(target) = cursor.edge {
            self.mission
                .scenario_maps()
                .and_then(|maps| {
                    self.gaze
                        .scenario_edges(maps)
                        .into_iter()
                        .find_map(|square| match square {
                            EdgeSquare::Shown { at, cell, .. } if at == target => {
                                Some((self.edge_square_rows(Some(square)), Some(cell)))
                            }
                            _ => None,
                        })
                })
                .unwrap_or_default()
        } else if self.gaze.sees(cursor.at) {
            (
                self.square_rows(cursor.at),
                self.world().map().at(cursor.at),
            )
        } else {
            (Vec::new(), None)
        };
        let mut subjects = [None, None, None];
        let mut sign = None;
        for row in rows {
            let index = match Key::read(row.id) {
                Some(Key::Monster(_) | Key::Npc(_)) => 0,
                Some(Key::Line(_, 1)) => 1,
                Some(Key::Line(_, 0)) => 2,
                Some(Key::Text(8 | 9)) if cursor.edge.is_some() || cursor.dz != 0 => 0,
                Some(Key::Text(1)) if cursor.edge.is_some() => 1,
                Some(Key::Text(0)) if cursor.edge.is_some() => 2,
                Some(Key::Line(_, 2)) => {
                    sign = Some(row.cells.join(" "));
                    continue;
                }
                _ => continue,
            };
            subjects[index] = Some(row);
        }
        if let Some(cell) = visible_cell {
            let data = self.world().map().catalog();
            for (index, tile) in [(1, cell.furniture), (2, Some(cell.terrain))] {
                if let (Some(row), Some(tile)) = (&mut subjects[index], tile) {
                    self.describe_harvest(tile, &mut row.detail);
                    let block = if index == 1 {
                        data.furniture_takedown(&tile.id)
                    } else {
                        data.terrain_takedown(&tile.id)
                    };
                    self.describe_takedown(block, &mut row.detail);
                }
            }
        }
        if cursor.dz == 0 && cursor.edge.is_none() && cursor.at == self.world().player() {
            let world = self.world();
            let language = self.view.language;
            let name = self
                .mission
                .survivor_name()
                .unwrap_or(self.tr("당신", "You"));
            let mut avatar = PanelRow::new(Key::Text(0).id(), ["", name]);
            let mut lines = Vec::new();
            if let Some(injuries) = world.injuries() {
                lines.extend(injuries.parts().map(|(part, state)| {
                    format!("{} {}/{}", language.body_part(part), state.hp, state.max_hp)
                }));
            }
            let empty = self.tr("없음", "Nothing");
            let weapon = world
                .weapon()
                .map_or(empty, |kind| language.item_name_of(world, kind));
            lines.push(format!(
                "{} {weapon}",
                self.tr("들고 있는 것:", "Wielding:")
            ));
            let worn: Vec<_> = world
                .worn_armor_ids()
                .filter_map(|id| world.instance(id))
                .map(|it| self.name(it))
                .collect();
            let clothes = if worn.is_empty() {
                empty.to_owned()
            } else {
                worn.join(", ")
            };
            lines.push(format!("{} {clothes}", self.tr("착용:", "Wearing:")));
            avatar.detail = lines.join(" · ");
            subjects[0] = Some(avatar);
        }
        let first = subjects.iter().position(Option::is_some).unwrap_or(2);
        let labels = [
            (
                'c',
                self.tr("생물", "Creature"),
                self.tr(
                    "이곳에는 아무도 없습니다.",
                    "You do not see any creature here.",
                ),
            ),
            (
                'f',
                self.tr("가구", "Furniture"),
                self.tr(
                    "이곳에는 가구가 없습니다.",
                    "You do not see any furniture here.",
                ),
            ),
            (
                't',
                self.tr("지형", "Terrain"),
                self.tr(
                    "이곳이 어떤 지형인지 보이지 않습니다.",
                    "You can't see the terrain here.",
                ),
            ),
        ];
        let mut list = ListPanel::new(PANEL.id, self.tr("상세 설명", "Extended description"));
        for (index, (key, label, missing)) in labels.into_iter().enumerate() {
            let mut row = PanelRow::new(Key::Text(index as u16).id(), [label]);
            row.shortcut = Some(key);
            row.enabled = false;
            if let Some(subject) = subjects[index].take() {
                row.cells.extend(subject.cells.into_iter().skip(1));
                row.detail = subject.detail;
            } else {
                row.detail = missing.to_owned();
            }
            if let Some(sign) = &sign {
                if !row.detail.is_empty() {
                    row.detail.push_str(" · ");
                }
                row.detail.push_str(sign);
            }
            list.rows.push(row);
        }
        list.rows.rotate_left(first);
        list
    }

    fn square_rows(&self, at: Point) -> Vec<PanelRow> {
        let world = self.world();
        let mut rows: Vec<PanelRow> = Vec::new();
        let mut lines = self.lines(at).into_iter().peekable();
        let row = |(line, cells, detail): SquareLine| {
            let mut row = PanelRow::new(Key::Line(at, line).id(), cells);
            row.detail = detail;
            row
        };
        // Terrain, furniture, sign, fields and trap, then what is on them.
        while let Some(line) = lines.next_if(|l| !matches!(l.0, 5 | 6)) {
            rows.push(row(line));
        }
        let seen = self.gaze.sees(at);
        if seen {
            for m in world.monsters().iter().filter(|m| m.position == at) {
                if m.hp > 0 && self.gaze.sees_creature(m) {
                    let category = self.tr("생물", "Creature").to_owned();
                    let cells = vec![category, self.name_of_monster(m)];
                    rows.push(self.creature_row(m, cells));
                }
            }
            let residents = world
                .npcs()
                .filter(|n| n.alive() && n.zone == world.active_zone() && n.position == at);
            for n in residents {
                let name = self.view.inspected_resident(self.mission, &n.name);
                let cells = [self.tr("생물", "Creature").to_owned(), name.to_owned()];
                let mut entry = PanelRow::new(Key::Npc(n.id).id(), cells);
                if self.mission.scenario_world() {
                    entry.detail =
                        super::community::describe_resident(world, n, self.view.language);
                }
                // The page of this square is open already.
                entry.enabled = false;
                rows.push(entry);
            }
            if let Some(v) = world.vehicle_at(at) {
                let cells = [
                    self.tr("차량", "Vehicle").to_owned(),
                    self.view.language.vehicle_name(world, v).into_owned(),
                ];
                let mut row = PanelRow::new(Key::Vehicle(v.id, at).id(), cells);
                row.terms = vec![self.view.language.vehicle_model(world, v).to_owned()];
                rows.push(row);
            }
        }
        if self.gaze.sees_items(at) {
            let catalog = world.map().catalog();
            for body in world.corpses().filter(|c| c.position == at) {
                let state = self.body_state(body.pulped, body.revive_at.is_some());
                let name = self
                    .view
                    .language
                    .monster_name_by_id(catalog, &body.monster);
                let cells = vec![
                    self.tr("시체", "Corpse").to_owned(),
                    self.body_label(name, state),
                ];
                rows.push(self.body_row(body.slot, &body.monster, state, cells));
            }
            // By name in English, so that both languages agree. The number
            // counts objects, not rounds.
            let mut groups: Vec<Group> = self.groups();
            for group in &mut groups {
                group.members.retain(|m| m.0.position == Some(at));
            }
            groups.retain(|g| !g.members.is_empty());
            let english = View {
                language: Language::En,
                color: false,
            };
            groups.sort_by_cached_key(|g| {
                let first = g.members[0].0;
                let name = english.instance_name(self.mission, first).to_string();
                (name, g.key.2)
            });
            for group in groups {
                let first = group.members[0].0;
                let n = group.members.len();
                let count = if n > 1 {
                    format!("[{n}]")
                } else {
                    String::new()
                };
                let cells = vec![
                    self.tr("물품", "Item").to_owned(),
                    self.name(first) + &self.wear(group.key.2),
                    count,
                ];
                rows.push(self.item_row(first, cells));
            }
        }
        rows.extend(lines.map(row));
        let near = at != world.player()
            && at.x.abs_diff(world.player().x) <= 1
            && at.y.abs_diff(world.player().y) <= 1;
        let refusal = match world.peek_block(at) {
            Some(PeekBlock::Shell) if near => Some(self.tr(
                "등껍질 안에서는 엿볼 수 없습니다.",
                "You cannot peek from inside your shell.",
            )),
            Some(PeekBlock::Riding) if near => Some(self.tr(
                "탄 채로는 엿볼 수 없습니다.",
                "You cannot peek while riding.",
            )),
            _ => None,
        };
        if let Some(text) = refusal {
            let mut entry = PanelRow::new(Key::Text(0).id(), [text]);
            entry.enabled = false;
            rows.push(entry);
        }
        rows
    }

    fn text_rows(&self, paragraphs: &[String]) -> Vec<PanelRow> {
        paragraphs
            .iter()
            .filter(|p| !p.is_empty())
            .flat_map(|p| p.split('\n').flat_map(|line| wrap(line, WIDTH)))
            .zip(0..)
            .map(|(line, n)| PanelRow::new(Key::Text(n).id(), [line]))
            .collect()
    }

    /// The text page of one thing. None when it cannot be seen any more.
    fn detail(&self, key: Key, edges: VisibleEdges) -> Option<(String, Vec<PanelRow>)> {
        let world = self.world();
        let catalog = world.map().catalog();
        match key {
            Key::Line(at, line) => {
                let (_, cells, detail) = self.lines(at).into_iter().find(|l| l.0 == line)?;
                let title = cells.get(1).unwrap_or(&cells[0]).clone();
                Some((title, self.text_rows(&[detail])))
            }
            Key::Item(id) => {
                let it = self.in_view(id).or_else(|| self.candidate(id, None))?;
                let text = self.item_description(it);
                let title = self.name(it) + &self.wear(self.damage(it));
                Some((title, self.text_rows(&[text])))
            }
            Key::EdgeItem(_) | Key::EdgeBody(_) | Key::EdgeVehicle(_) => {
                self.edge_object_detail(key, edges.squares)
            }
            Key::EdgeMonster(at) | Key::EdgeNpc(at) => {
                let sighting = edges.creatures.iter().find(|s| {
                    s.at == at
                        && matches!(
                            (s.subject, key),
                            (EdgeSubject::Monster { .. }, Key::EdgeMonster(_))
                                | (EdgeSubject::Resident(_), Key::EdgeNpc(_))
                        )
                })?;
                let row = self.edge_row(sighting);
                let mut text = vec![row.detail, row.cells[2].clone(), row.cells[3].clone()];
                if let EdgeSubject::Monster { attitude, .. } = sighting.subject {
                    if !world.inattentive() {
                        text.push(self.view.reaction(attitude).1.to_owned());
                    }
                }
                Some((row.cells[1].clone(), self.text_rows(&text)))
            }
            Key::Monster(id) => {
                let found = world.creatures_in_view(&self.gaze);
                let m = found.iter().find_map(|s| match s.what {
                    Subject::Monster(m) if s.id == id => Some(m),
                    _ => None,
                });
                // The one on the square of the eyes is not in the list.
                let m = m.or_else(|| {
                    world
                        .monsters()
                        .iter()
                        .find(|m| world.monster_row_id(m) == id && self.gaze.sees_creature(m))
                })?;
                let look = world.monster_look(&self.gaze, m);
                let language = self.view.language;
                let mut text = vec![
                    self.description(Described::Monster, m.kind.id()),
                    condition_name(language, look.condition).to_owned(),
                    pace_name(language, look.pace).to_owned(),
                ];
                if let Some(attitude) = look.attitude {
                    text.push(self.view.reaction(attitude).1.to_owned());
                }
                text.push(
                    if look.sees_you {
                        self.tr(
                            "당신의 현재 위치를 볼 수 있습니다.",
                            "Can see to your current location",
                        )
                    } else {
                        self.tr(
                            "당신의 현재 위치를 볼 수 없습니다.",
                            "Can't see to your current location",
                        )
                    }
                    .to_owned(),
                );
                Some((self.name_of_monster(m), self.text_rows(&text)))
            }
            Key::Body(slot) => {
                let body = world.corpses().find(|c| c.slot == slot)?;
                if !self.gaze.sees_items(body.position) {
                    return None;
                }
                let text = self.description(Described::Monster, &body.monster);
                let title = format!(
                    "{} {}",
                    self.tr("시체", "Corpse"),
                    self.view
                        .language
                        .monster_name_by_id(catalog, &body.monster)
                );
                Some((title, self.text_rows(&[text])))
            }
            Key::Vehicle(id, _) => {
                let found = world.vehicles_in_view(&self.gaze);
                let v = found.iter().find_map(|s| match s.what {
                    Subject::Vehicle(v) if v.id == id => Some(v),
                    _ => None,
                })?;
                let look = world.vehicle_look(id)?;
                let vehicle_title = self.view.language.vehicle_name(world, v).into_owned();
                let mut text = vec![
                    format!("[{vehicle_title}]"),
                    format!(
                        "{}: {} {}",
                        self.tr("속도", "Speed"),
                        look.speed,
                        self.tr("칸", "squares")
                    ),
                    format!(
                        "{}: {}",
                        self.tr("엔진", "Engine"),
                        if look.engine {
                            self.tr("켜짐", "on")
                        } else {
                            self.tr("꺼짐", "off")
                        }
                    ),
                ];
                if let Some(wheels) = look.wheels {
                    text.push(
                        if wheels {
                            self.tr(
                                "이 차량에 바퀴가 충분합니다.",
                                "This vehicle has enough wheels.",
                            )
                        } else {
                            self.tr(
                                "이 차량에 바퀴가 부족합니다.",
                                "This vehicle does not have enough wheels.",
                            )
                        }
                        .to_owned(),
                    );
                }
                text.push(format!(
                    "{}: {}",
                    self.tr("상태", "Status"),
                    wreckage_name(self.view.language, look.state)
                ));
                if let Some((used, total)) = look.cargo_ml {
                    text.push(format!(
                        "{}: {:.2} / {:.2} L",
                        self.tr("화물", "Cargo"),
                        used as f64 / 1000.0,
                        total as f64 / 1000.0
                    ));
                }
                Some((vehicle_title, self.text_rows(&text)))
            }
            _ => None,
        }
    }

    fn in_view(&self, id: u64) -> Option<ItemInstance> {
        self.world()
            .items_in_view(&self.gaze)
            .into_iter()
            .find_map(|s| match s.what {
                Subject::Item(it) if it.id == id => Some(it),
                _ => None,
            })
    }

    /// A candidate of the comparison. None as the scope means within reach.
    fn candidate(&self, id: u64, scope: Option<Beside>) -> Option<ItemInstance> {
        let scope = scope.unwrap_or(Beside::Reach);
        self.world()
            .comparable_items(&self.gaze, scope)
            .into_iter()
            .find(|it| it.id == id)
    }

    /// The scope of a comparison that starts with `first`.
    fn scope(&self, pages: &[Key], first: u64) -> Beside {
        if pages.contains(&Key::First) {
            return Beside::Reach;
        }
        self.world()
            .instance(first)
            .and_then(|it| it.position)
            .map_or(Beside::Reach, Beside::Square)
    }

    fn choices(&self, scope: Beside, without: Option<u64>) -> Vec<PanelRow> {
        self.world()
            .comparable_items(&self.gaze, scope)
            .into_iter()
            .filter(|it| Some(it.id) != without)
            .map(|it| {
                let place = if self.world().instance(it.id).is_none() {
                    self.tr("화물", "Cargo")
                } else if it.position.is_some() {
                    self.tr("지면", "Ground")
                } else {
                    self.tr("소지", "Carried")
                };
                let name = self.name(it) + &self.wear(self.damage(it));
                let mut row = self.item_row(it, vec![name, place.to_owned()]);
                row.id = Key::Compare(it.id).id();
                row
            })
            .collect()
    }

    fn figure_name(&self, figure: &Figure) -> String {
        use FigureKind::*;
        let (ko, en) = match figure.kind {
            Volume => ("부피", "Volume"),
            Weight => ("무게", "Weight"),
            Bash => ("타격", "Bash"),
            Cut => ("절단", "Cut"),
            Pierce => ("관통", "Pierce"),
            Hurt(kind) => return format!("{kind:?}"),
            MinReach => ("최소 거리", "Minimum range"),
            MaxReach => ("최대 거리", "Maximum range"),
            ToHit => ("명중 보정", "To-hit bonus"),
            AttackMoves => ("공격 이동력", "Moves per attack"),
            Stamina => ("지구력 소모", "Stamina cost"),
            Storage => ("저장 공간", "Storage"),
            Coverage => ("덮는 비율", "Coverage"),
            Encumbrance => ("방해도", "Encumbrance"),
            Warmth => ("보온력", "Warmth"),
            GuardBash => ("타격 방어", "Bash protection"),
            GuardCut => ("절단 방어", "Cut protection"),
            GuardBullet => ("총탄 방어", "Ballistic protection"),
            GuardAcid => ("산 방어", "Acid protection"),
            GuardFire => ("불 방어", "Fire protection"),
            GuardEnvironment => ("환경 방어", "Environmental protection"),
            ShotGun => ("총의 피해", "Ranged damage"),
            ShotAmmo => ("탄의 피해", "Ammunition damage"),
            ShotTotal => ("총 피해", "Total damage"),
            ArmorMultGun => ("방어 배수", "Armor multiplier"),
            ArmorMultAmmo => ("탄 방어 배수", "Ammo armor multiplier"),
            ArmorMultTotal => ("총 방어 배수", "Total armor multiplier"),
            Pellets => ("산탄 수", "Pellets"),
            Range => ("최대 사거리", "Maximum range"),
            PierceGun => ("총의 방어 관통", "Armor-pierce"),
            PierceAmmo => ("탄의 방어 관통", "Ammo armor-pierce"),
            PierceTotal => ("총 방어 관통", "Total armor-pierce"),
            FactorGun => ("피해 배수", "Damage multiplier"),
            FactorAmmo => ("탄 피해 배수", "Ammo multiplier"),
            FactorTotal => ("총 피해 배수", "Total multiplier"),
            DispersionGun => ("분산", "Dispersion"),
            DispersionAmmo => ("탄 분산", "Ammo dispersion"),
            DispersionTotal => ("총 분산", "Total dispersion"),
            SightDispersion => ("조준기 분산", "Sight dispersion"),
            Recoil => ("반동", "Effective recoil"),
            Reload => ("장전 시간", "Reload time"),
            ReloadRound => ("한 발 장전 시간", "Reload per round"),
            RoundDamage => ("탄약 피해", "Damage"),
            RoundFactor => ("탄약 피해 배수", "Damage multiplier"),
            RoundPierce => ("탄약 방어 관통", "Armor-pierce"),
            RoundArmorMult => ("탄약 방어 배수", "Armor multiplier"),
            RoundRange => ("탄약 사거리", "Range"),
            RoundDispersion => ("탄약 분산", "Dispersion"),
            RoundRecoil => ("탄약 반동", "Recoil"),
            Calories => ("열량(kcal)", "Calories (kcal)"),
            Quench => ("갈증 해소", "Quench"),
            Enjoyability => ("즐거움", "Enjoyability"),
            Healthy => ("건강", "Healthy"),
            Portions => ("분량", "Portions"),
        };
        self.tr(ko, en).to_owned()
    }

    fn value(figure: &Figure) -> String {
        use FigureKind::*;
        let v = figure.value;
        match figure.kind {
            Volume => format!("{v:.3} L"),
            Weight => format!("{v:.2} kg"),
            Storage => format!("{v:.2} L"),
            FactorGun | FactorAmmo | FactorTotal | ArmorMultGun | ArmorMultAmmo
            | ArmorMultTotal | RoundFactor | RoundArmorMult => format!("{v:.2}"),
            _ => format!("{v:.0}"),
        }
    }

    fn comparison(&self, a: ItemInstance, b: ItemInstance) -> Vec<PanelRow> {
        let world = self.world();
        let (left, right) = (world.figures(a.id), world.figures(b.id));
        // A sign for each row: rows have no colour of their own.
        let mut table = Vec::new();
        let mut used = vec![false; right.len()];
        for figure in &left {
            let partner = right.iter().enumerate().find(|(_, other)| {
                look_verdict(figure, std::slice::from_ref(*other)) != Verdict::Alone
                    && other.kind.plain() == figure.kind.plain()
                    && (!figure.kind.plain() || other.kind == figure.kind)
            });
            let sign = match look_verdict(figure, &right) {
                Verdict::Better => "<",
                Verdict::Worse => ">",
                Verdict::Equal => "=",
                Verdict::Alone => "-",
                Verdict::Plain => "",
            };
            let other = partner.map(|(n, other)| {
                used[n] = true;
                Self::value(other)
            });
            table.push((figure, Some(Self::value(figure)), other, sign));
        }
        for (figure, &done) in right.iter().zip(&used) {
            if !done {
                let sign = if figure.kind.plain() { "" } else { "-" };
                table.push((figure, None, Some(Self::value(figure)), sign));
            }
        }
        table
            .into_iter()
            .zip(0u16..)
            .map(|((figure, left, right, sign), n)| {
                let none = || "-".to_owned();
                let cells = [
                    self.figure_name(figure),
                    left.unwrap_or_else(none),
                    right.unwrap_or_else(none),
                    sign.to_owned(),
                ];
                let mut row = PanelRow::new(Key::Figure(n).id(), cells);
                row.detail = match sign {
                    "<" => self.tr("왼쪽이 낫습니다.", "The left one is better."),
                    ">" => self.tr("오른쪽이 낫습니다.", "The right one is better."),
                    "=" => self.tr("같습니다.", "They are equal."),
                    "-" => self.tr("한쪽에만 있습니다.", "Only one of them has it."),
                    _ => "",
                }
                .to_owned();
                row.detail = format!("A: {}  B: {}  {}", self.name(a), self.name(b), row.detail);
                row
            })
            .collect()
    }
}

impl View {
    /// The figures of `it`, each with its verdict against `other`.
    pub(super) fn compared_figures(
        &self,
        mission: &Mission,
        it: ItemInstance,
        other: ItemInstance,
    ) -> Vec<super::items::comparison::ComparedFigure> {
        let world = &mission.world;
        let look = Look {
            view: View {
                language: self.language,
                color: false,
            },
            mission,
            gaze: world.gaze(),
        };
        let others = world.figures(other.id);
        world
            .figures(it.id)
            .iter()
            .map(|figure| super::items::comparison::ComparedFigure {
                name: look.figure_name(figure),
                value: Look::value(figure),
                verdict: match look_verdict(figure, &others) {
                    Verdict::Better => "better",
                    Verdict::Worse => "worse",
                    Verdict::Equal => "equal",
                    Verdict::Alone | Verdict::Plain => "",
                },
            })
            .collect()
    }
}

/// The text of a page that shows a thing that cannot be seen any more.
fn gone(language: Language) -> ListPanel {
    ListPanel::new(PANEL.id, language.text("사라졌습니다.", "It is gone."))
}

pub(crate) fn list(game: &Session, menu: &PanelMenu, language: Language) -> ListPanel {
    let page = menu.pages.last().and_then(|page| Key::read(page.key));
    let world = &game.mission.world;
    let Some(maps) = game
        .mission
        .scenario_maps()
        .filter(|_| menu.pages.is_empty() || page.and_then(Key::nearby_edge).is_some())
    else {
        return list_with_edges(game, menu, language, VisibleEdges::default());
    };
    let squares = world.gaze().scenario_edges(maps);
    let creatures = world.creatures_on_edges(&squares);
    list_with_edges(
        game,
        menu,
        language,
        VisibleEdges {
            creatures: &creatures,
            squares: &squares,
        },
    )
}

pub(crate) fn list_with_edges(
    game: &Session,
    menu: &PanelMenu,
    language: Language,
    edges: VisibleEdges,
) -> ListPanel {
    let mission = &game.mission;
    let world = &mission.world;
    let look = Look {
        view: View {
            language,
            color: false,
        },
        mission,
        gaze: world.gaze(),
    };
    if let Some(cursor) = menu.return_look.filter(|_| menu.id == PANEL.id) {
        return look.extended_description(cursor);
    }
    let tr = |ko: &'static str, en: &'static str| language.text(ko, en);
    let pages: Vec<_> = menu.pages.iter().filter_map(|p| Key::read(p.key)).collect();
    if pages.len() != menu.pages.len() {
        return gone(language);
    }
    let corner = if world.peeked().is_some() || world.peeked_edge().is_some() {
        tr(" (엿보는 칸에서)", " (from the corner)")
    } else {
        ""
    };
    let selected = menu.row.and_then(Key::read);
    let mut list = match pages.last().copied() {
        None => {
            let mut title = format!("{}{corner}", tr("둘러보기", "Look around"));
            if menu.cursor.is_some_and(|c| c.fast) {
                title.push_str(&format!(" ×{}", game.fast_scroll_offset()));
            }
            let mut list = ListPanel::new(PANEL.id, title);
            if let Some(cursor) = menu.cursor.filter(|cursor| cursor.dz != 0) {
                list.title
                    .push_str(&format!(" · Z {:+}", world.elevation() + cursor.dz));
                return list;
            }
            look.everything(edges, menu, &mut list);
            list.empty = list.rows.is_empty().then(|| {
                tr(
                    "보이는 물품, 생물, 차량이 없습니다.",
                    "You see no items, creatures or vehicles.",
                )
                .to_owned()
            });
            list
        }
        Some(Key::Square(at)) => {
            if world.map().at(at).is_none() {
                return gone(language);
            }
            let title = look.square_title(look.gaze.from(), at);
            let mut list = ListPanel::new(PANEL.id, format!("{title}{corner}"));
            list.rows = look.square_rows(at);
            list
        }
        Some(Key::EdgeSquare(at)) => {
            return look
                .edge_square(at, corner)
                .unwrap_or_else(|| gone(language));
        }
        Some(Key::Places(id)) => {
            let mut list = ListPanel::new(PANEL.id, tr("놓인 곳", "Places"));
            list.rows = look.places(id);
            if list.rows.is_empty() {
                return gone(language);
            }
            list
        }
        Some(Key::First) => {
            let title = tr("비교할 물품 고르기", "Choose an item to compare");
            let mut list = ListPanel::new(PANEL.id, title);
            list.rows = look.choices(Beside::Reach, None);
            list.empty = list.rows.is_empty().then(|| {
                tr(
                    "비교할만한 것이 없습니다.",
                    "There are no items to compare.",
                )
                .to_owned()
            });
            list
        }
        Some(Key::Compare(last)) => {
            // The page before can be the first item of the comparison.
            let first = pages.iter().rev().skip(1).find_map(|k| match *k {
                Key::Compare(id) => Some(id),
                _ => None,
            });
            let scope = look.scope(&pages, first.unwrap_or(last));
            let item = |id| look.candidate(id, Some(scope));
            match (first.map(item), item(last)) {
                (None, Some(a)) => {
                    let title = format!("{}: {}", tr("비교", "Compare"), look.name(a));
                    let mut list = ListPanel::new(PANEL.id, title);
                    list.rows = look.choices(scope, Some(a.id));
                    list.empty = list.rows.is_empty().then(|| {
                        tr(
                            "비교할만한 것이 없습니다.",
                            "There are no items to compare.",
                        )
                        .to_owned()
                    });
                    list
                }
                (Some(Some(a)), Some(b)) => {
                    let title = format!("A: {}  B: {}", look.name(a), look.name(b));
                    let mut list = ListPanel::new(PANEL.id, title);
                    list.rows = look.comparison(a, b);
                    list
                }
                _ => return gone(language),
            }
        }
        Some(key) => {
            let Some((title, rows)) = look.detail(key, edges) else {
                return gone(language);
            };
            let mut list = ListPanel::new(PANEL.id, title);
            list.rows = rows;
            list
        }
    };
    offer(&mut list, &look, &pages, selected, language);
    list
}

/// The actions of the page for the chosen row.
fn offer(
    list: &mut ListPanel,
    look: &Look,
    pages: &[Key],
    selected: Option<Key>,
    language: Language,
) {
    let tr = |ko: &'static str, en: &'static str| language.text(ko, en);
    let world = look.world();
    let (top, on_square) = match pages.last() {
        None => (true, false),
        Some(Key::Square(_)) => (false, true),
        Some(Key::Places(_)) => (false, false),
        Some(Key::First) => {
            list.action('.', tr("고르기", "Choose"));
            return;
        }
        Some(Key::Compare(_)) => {
            if matches!(selected, Some(Key::Compare(_))) {
                list.action('.', tr("비교", "Compare"));
            }
            return;
        }
        Some(_) => return,
    };
    // A disabled row is refused, so it offers nothing.
    let row = selected.filter(|key| list.rows.iter().any(|r| r.id == key.id() && r.enabled));
    let shown = row.filter(|key| !matches!(key, Key::Text(_) | Key::Figure(_)));
    if let Some(key) = shown {
        list.action('.', tr("자세히", "Details"));
        if matches!(key, Key::Item(_)) {
            list.action('c', tr("비교", "Compare"));
            if top {
                list.action('n', tr("놓인 곳", "Places"));
            }
        }
        if let Some(at) = place(world, key) {
            if on_square {
                list.action('l', tr("다른 칸", "Other square"));
            } else {
                list.action('m', tr("지도에서 보기", "Show on map"));
            }
            if world.peek_block(at).is_none() {
                let moves = world.elapsed_cost(200);
                let seconds = (moves + 50) / 100;
                list.action(
                    'e',
                    language.text(
                        &format!("엿보기 ({seconds}초)"),
                        &format!("Peek ({seconds} s)"),
                    ),
                );
            }
        }
    }
    if top {
        list.action('i', tr("소지품 비교", "Compare own items"));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;

    /// Inspect the same edge through both languages. Fading to a memory
    /// must discard the visible objects and their descriptions, and none
    /// of these rows may target a similarly placed object on the active map.
    #[test]
    fn edge_square_details_are_read_only_and_follow_sight() {
        let game = crate::client::tests::shelter();
        let mission = &game.mission;
        let data = mission.world.map().catalog();
        let at = [-1, 1];
        let mut objects = crt_core::EdgeObjects::default();
        objects.monster = Some(crt_core::ZombieKind::Basic);
        objects.burning = true;
        objects.item = Some(crt_core::Item::Bandage);
        objects.more_items = true;
        objects.field = Some((FieldKind::Smoke, 1));
        objects.trap = Some(data.trap("tr_beartrap").unwrap());
        let seen = EdgeSquare::Shown {
            at,
            cell: crt_core::Cell {
                terrain: data.terrain("t_dirt").unwrap(),
                furniture: Some(data.furniture("f_table").unwrap()),
            },
            objects,
            dim: false,
        };
        let mut ids = Vec::new();
        for language in [Language::En, Language::Ko] {
            let look = Look {
                view: View {
                    language,
                    color: false,
                },
                mission,
                gaze: mission.world.gaze(),
            };
            let rows = look.edge_square_rows(Some(seen));
            assert_eq!(rows.len(), 6);
            assert!(rows
                .iter()
                .all(|row| { !row.enabled && matches!(Key::read(row.id), Some(Key::Text(_))) }));
            assert_eq!(rows[4].cells[2], language.text("불붙음", "On fire"));
            assert_eq!(rows[5].cells[1], language.text("붕대", "Bandages"));
            let keys: Vec<_> = rows.iter().map(|row| row.id).collect();
            assert_eq!(keys.iter().collect::<BTreeSet<_>>().len(), keys.len());
            ids.push(keys);
            for glyph in [Some('#'), None] {
                let remembered = glyph.map(|glyph| EdgeSquare::Memory { at, glyph, kind: 0 });
                let hidden = look.edge_square_rows(remembered);
                assert_eq!(hidden.len(), 1);
                assert!(!hidden[0].enabled && hidden[0].detail.is_empty());
                let name = language.text("기억 속 지형", "Remembered terrain");
                let expected = glyph.map_or_else(String::new, |g| format!("{name} {g}"));
                assert_eq!(hidden[0].cells[1], expected);
            }
            let menu = PanelMenu {
                id: PANEL.id.to_owned(),
                pages: vec![crate::controls::panels::Page {
                    key: Key::EdgeSquare(at).id(),
                    row: 0,
                }],
                ..Default::default()
            };
            let page = list_with_edges(&game, &menu, language, VisibleEdges::default());
            assert!(!page.rows.is_empty() && page.actions.is_empty());
            assert!(page.rows.iter().all(|r| !r.enabled));
        }
        assert_eq!(ids[0], ids[1]);
    }

    /// The edge inspector must preserve negative fire age for a visible
    /// brazier, and never infer a fuel estimate for an open ground fire.
    #[test]
    fn edge_fireplace_details_use_only_the_observed_fuel() {
        let game = crate::client::tests::shelter();
        let mission = &game.mission;
        let world = &mission.world;
        let data = world.map().catalog();
        let at = [-1, 1];
        let mut objects = crt_core::EdgeObjects::default();
        objects.field = Some((FieldKind::Fire, 1));
        objects.fire_age = Some(-7200);
        let square = |furniture| EdgeSquare::Shown {
            at,
            cell: crt_core::Cell {
                terrain: data.terrain("t_dirt").unwrap(),
                furniture,
            },
            objects,
            dim: false,
        };
        for language in [Language::En, Language::Ko] {
            let look = Look {
                view: View {
                    language,
                    color: false,
                },
                mission,
                gaze: world.gaze(),
            };
            let expected = fire_text(language, 1, -7200, world.skill("survival"));
            let visible = look.edge_square_rows(Some(square(data.furniture("f_brazier"))));
            assert!(visible
                .iter()
                .any(|row| row.detail == expected && !row.enabled));
            for other in [
                square(None),
                EdgeSquare::Memory {
                    at,
                    glyph: '#',
                    kind: 0,
                },
            ] {
                let rows = look.edge_square_rows(Some(other));
                assert!(rows.iter().all(|row| row.detail != expected));
            }
        }
    }

    /// BN's fire sentence at the limits that BN uses: a skilled survivor
    /// gets a range, an unskilled one a phrase, and a big fire no estimate.
    #[test]
    fn the_fire_sentence_follows_bn() {
        let en = |intensity, age, skill| fire_text(Language::En, intensity, age, skill);
        assert!(en(2, 0, 9).ends_with("how long it will last."));
        assert!(en(1, 600, 0).ends_with("go out soon without extra fuel."));
        // 1200 s left, no uncertainty at skill 5.
        assert!(en(1, 600, 5).ends_with("maybe about 20 minutes, but might also go out sooner."));
        // Skill 3: 2 / 5 of 1200 s either way.
        assert!(en(1, 600, 3).contains("between about 12 minutes to about 28 minutes"));
        assert!(en(1, -600, 0).contains("quite decent"));
        assert!(en(1, -7200, 0).contains("looks solid"));
        // Two and a half hours are half a step between whole hours.
        assert!(en(1, -7200, 5).ends_with("for about less than 3 hours."));
    }

    /// Checks: opening Look around with `` ` `` returns straight to the map on `Esc`
    /// (both from the cursor and from a square detail page opened from the cursor),
    /// formats distance `1` as singular `"1 square"`, and clears the stale title when
    /// pressing `l` (`Other square`).
    /// Why: guards against `B-08` and `BUG-13` look-around modal-stack bugs.
    /// How: drive `client::apply` with `` ` ``, `Right`, `Enter`, `l`, and `Esc`.
    #[test]
    fn look_cursor_escape_returns_to_map_and_uses_singular_square() {
        use crate::client::{tests::Table, Command, Input};
        use crate::controls::Mode;
        let mut game =
            crate::client::tests::campaign(crate::mission::CampaignRules::default(), None);
        let mut table = Table::new(&game);
        table.done(Command::Key { key: '`' }, &mut game);
        assert_eq!(game.mode, Mode::Panel);
        assert!(game.map_cursor().is_some());
        table.press(Input::Esc, &mut game);
        assert_eq!(game.mode, Mode::Move);

        table.done(Command::Key { key: '`' }, &mut game);
        table.press(Input::Right, &mut game);
        table.press(Input::Enter, &mut game);
        let panel = list(&game, game.panel().unwrap(), Language::En);
        assert!(
            panel.title.starts_with("1 square E"),
            "expected singular square title: {}",
            panel.title
        );
        let before_commands = game.commands().to_owned();
        table.done(Command::Key { key: 'l' }, &mut game);
        assert_eq!(game.commands(), before_commands);
        assert!(game.map_cursor().is_some());
        assert!(game.panel().unwrap().pages.is_empty());
        let cursor_panel = list(&game, game.panel().unwrap(), Language::En);
        assert_eq!(cursor_panel.title, "Look around");
        table.press(Input::Esc, &mut game);
        assert_eq!(game.mode, Mode::Move);

        table.done(Command::Key { key: '`' }, &mut game);
        table.press(Input::Right, &mut game);
        table.press(Input::Enter, &mut game);
        table.press(Input::Esc, &mut game);
        assert_eq!(game.mode, Mode::Move);
    }

    /// What: Look around and Nearby list rows distinguish pulped corpses from
    /// revivable corpses in both English and Korean labels, details, and filter
    /// terms (#403).
    /// Why: both previously displayed identical `Corpse zombie` rows with the
    /// same generic monster description.
    /// How: inspect `body_state`, `body_label`, and `body_row` for pulped,
    /// revivable, and inert corpses in EN and KO.
    #[test]
    fn corpse_rows_distinguish_pulped_and_revivable_in_both_languages() {
        let game = crate::client::tests::campaign(crate::mission::CampaignRules::default(), None);
        for (lang, pulped_want, revive_want) in [
            (Language::En, "pulped", "revivable"),
            (Language::Ko, "파괴됨", "부활 가능"),
        ] {
            let view = View {
                language: lang,
                color: false,
            };
            let lens = Look {
                mission: &game.mission,
                view,
                gaze: game.mission.world.gaze(),
            };
            let pulped_state = lens.body_state(true, false);
            let revivable_state = lens.body_state(false, true);
            let inert_state = lens.body_state(false, false);
            assert_eq!(pulped_state, Some(pulped_want));
            assert_eq!(revivable_state, Some(revive_want));
            assert_eq!(inert_state, None);

            let pulped_row = lens.body_row(
                1,
                "mon_zombie",
                pulped_state,
                vec![lens.body_label("zombie", pulped_state)],
            );
            let revivable_row = lens.body_row(
                2,
                "mon_zombie",
                revivable_state,
                vec![lens.body_label("zombie", revivable_state)],
            );
            assert_ne!(pulped_row.cells, revivable_row.cells);
            assert!(pulped_row.cells[0].contains(pulped_want));
            assert!(revivable_row.cells[0].contains(revive_want));
            assert!(pulped_row.detail.starts_with(&format!("[{pulped_want}]")));
            assert!(revivable_row
                .detail
                .starts_with(&format!("[{revive_want}]")));
            assert!(pulped_row.terms.iter().any(|t| t == pulped_want));
            assert!(revivable_row.terms.iter().any(|t| t == revive_want));
        }
    }
}
