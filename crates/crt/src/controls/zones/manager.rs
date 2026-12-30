//! The BN manager has separate pages for adding a zone and choosing what to
//! edit. Only the resulting edit of a physical zone goes into the history.
use super::*;
use crate::controls::{panels::Page, Mode, PanelMenu};
use crt_core::{Point, World};
use serde::{Deserialize, Serialize};

const ADD: u64 = 1;
const EDIT: u64 = 2;
const TYPE: u64 = 3;
const NEW_NAME: &str = "new-name";
pub(super) const CREATE: &str = "create";

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct ZoneView {
    #[serde(default)]
    pub all: bool,
    #[serde(default)]
    pub hide_overlay: bool,
    #[serde(default)]
    pub grid: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    name: Option<String>,
}

impl ZoneView {
    pub(in crate::controls) fn clear_name(&mut self) {
        self.name = None;
    }

    pub(crate) fn is_default(&self) -> bool {
        *self == Self::default()
    }
}

impl PanelMenu {
    pub(crate) fn shows_zone(&self, game: &Session, zone: &LootZone) -> bool {
        zone.yours()
            && (!game.mission.scenario_world()
                || !self.picking_zone_type()
                    && (self.zone_view.all || near(&game.mission.world, zone)))
    }

    pub(crate) fn adding_zone(&self) -> bool {
        self.id == ID && self.pages.last().is_some_and(|page| page.key == ADD)
    }

    pub(crate) fn picking_zone_type(&self) -> bool {
        self.adding_zone() || self.retyping_zone().is_some()
    }

    fn retyping_zone(&self) -> Option<u64> {
        match self.pages.as_slice() {
            [edit, kind] if self.id == ID && edit.key == EDIT && kind.key == TYPE => Some(edit.row),
            _ => None,
        }
    }

    pub(crate) fn editing_zone(&self) -> Option<u64> {
        self.pages
            .last()
            .filter(|page| self.id == ID && page.key == EDIT)
            .map(|page| page.row)
    }

    pub(in crate::controls) fn valid_zone_view(&self, game: &Session) -> bool {
        if self.id != ID || !game.mission.scenario_world() {
            return self.zone_view.is_default();
        }
        if self.zone_view.name.as_ref().is_some_and(|name| {
            !self.adding_zone()
                || !self.cursor.is_some_and(|cursor| cursor.area)
                || name.len() > ZONE_NAME_LIMIT
                || name.chars().any(char::is_control)
        }) {
            return false;
        }
        match self.pages.as_slice() {
            [] => true,
            [page] if page.key == ADD && page.row == 0 => {
                self.cursor
                    .map_or(true, |c| c.area && self.zone_view.name.is_some())
                    && self
                        .edit
                        .as_ref()
                        .map_or(true, |e| e.is_filter() || e.field == NEW_NAME)
            }
            [page] if page.key == EDIT => {
                self.cursor.is_none()
                    && self.edit.as_ref().map_or(true, |e| e.is_filter())
                    && game
                        .mission
                        .world
                        .loot_zone(page.row)
                        .is_some_and(|zone| self.shows_zone(game, zone))
            }
            [page, choice] if self.retyping_zone().is_some() && choice.row == 2 => {
                self.cursor.is_none()
                    && self.edit.as_ref().map_or(true, |e| e.is_filter())
                    && game.mission.world.loot_zone(page.row).is_some_and(|zone| {
                        zone.yours() && (self.zone_view.all || near(&game.mission.world, zone))
                    })
            }
            _ => false,
        }
    }
}

/// BN's default is a center on the same floor, within fifty squares.
fn near(world: &World, zone: &LootZone) -> bool {
    let Some(here) = world.zone_square(world.player()) else {
        return false;
    };
    let [x, y, z] = center(zone);
    zone.map() == here.map.as_deref()
        && z == here.at[2]
        && x.abs_diff(here.at[0]).max(y.abs_diff(here.at[1])) <= 50
}

fn center(zone: &LootZone) -> [i32; 3] {
    let [a, b] = zone.corners();
    std::array::from_fn(|i| (i64::from(a[i]) + i64::from(b[i])).div_euclid(2) as i32)
}

impl Session<'_> {
    pub(in crate::controls) fn zone_action(&mut self, row: u64, action: char) -> Result<()> {
        if self.panel.adding_zone() {
            ensure!(action == '.', "choose a new zone type");
            self.panel.zone_view.name = None;
            return self.choose(ID, row, Deed::Act('e'));
        }
        if let Some(zone) = self.panel.retyping_zone() {
            ensure!(action == '.', "choose a zone type");
            let kind = kinds(data(self).context("missing zone types")?)
                .into_iter()
                .find(|kind| self.mission.world.next_loot_zone(&kind.id) == row)
                .context("no such zone type")?;
            let deed = Deed::Text {
                field: KIND.into(),
                text: kind.id.clone(),
            };
            return self.edit_zone(zone, deed);
        }
        if let Some(zone) = self.panel.editing_zone() {
            let key = match (action, row) {
                ('.', 1) => 'e',
                ('.', 2) => {
                    self.panel.pages.push(Page { key: TYPE, row });
                    self.panel.row = None;
                    self.panel.filter.clear();
                    return Ok(());
                }
                ('.', 3) => 'o',
                ('.', 4) => '.',
                ('.', 5) => 'm',
                ('l', 3) => 'l',
                _ => bail!("choose a zone property"),
            };
            return self.edit_zone(zone, Deed::Act(key));
        }
        match action {
            'a' | '.' => {
                let key = if action == 'a' { ADD } else { EDIT };
                self.panel.pages.push(Page { key, row });
                self.panel.row = None;
                self.panel.filter.clear();
            }
            'f' => {
                self.panel.zone_view.all = !self.panel.zone_view.all;
                self.panel.row = None;
                self.panel.filter.clear();
            }
            'g' => self.panel.zone_view.grid = !self.panel.zone_view.grid,
            'o' => self.panel.zone_view.hide_overlay = !self.panel.zone_view.hide_overlay,
            'm' => {
                let world = &self.mission.world;
                let zone = world
                    .loot_zone(row)
                    .filter(|zone| zone.yours())
                    .context("missing zone")?;
                let [x, y, z] = center(zone);
                let [x, y] = if zone.map().is_none() {
                    [x.div_euclid(24), y.div_euclid(24)]
                } else {
                    ensure!(
                        zone.map() == Some(world.active_zone()),
                        "zone on another map"
                    );
                    world.atlas_tile(Point {
                        x: u16::try_from(x)?,
                        y: u16::try_from(y)?,
                    })
                };
                self.cancel();
                self.overmap_cursor = Some([x, y, z]);
                self.overmap_fast = false;
                self.mode = Mode::Overmap;
            }
            'e' | 'd' => {
                let zone = self.mission.world.loot_zone(row).context("missing zone")?;
                ensure!(
                    zone.yours() && zone.enabled() != (action == 'e'),
                    "zone state changed"
                );
                return self.choose(ID, row, Deed::Act('a'));
            }
            'u' | 'n' => {
                // BN's + increases the zone's priority (later in the list).
                let key = match (self.panel.zone_view.all, action == 'u') {
                    (true, true) => 'd',
                    (true, false) => 'u',
                    (false, true) => 'n',
                    (false, false) => 'i',
                };
                return self.choose(ID, row, Deed::Act(key));
            }
            'x' => {
                let rows = crate::view::panels::visible(self);
                let index = rows.iter().position(|id| *id == row).unwrap_or(0);
                self.choose(ID, row, Deed::Act('x'))?;
                self.panel.row = index.checked_sub(1).and_then(|i| rows.get(i)).copied();
            }
            _ => bail!("unknown zone action"),
        }
        Ok(())
    }

    fn edit_zone(&mut self, zone: u64, deed: Deed) -> Result<()> {
        let before = self.panel.clone();
        self.panel.pages.clear();
        self.panel.row = Some(zone);
        self.panel.filter.clear();
        if let Err(error) = self.choose(ID, zone, deed) {
            self.panel = before;
            return Err(error);
        }
        Ok(())
    }

    /// Telling the manager a name still costs nothing. Commit name and
    /// corners together so cancelling either prompt creates no partial zone.
    pub(in crate::controls) fn zone_creation(&mut self, deed: Deed) -> Result<Option<Deed>> {
        match deed {
            Deed::Text { field, text } if field == NEW_NAME => {
                ensure!(
                    text.len() <= ZONE_NAME_LIMIT && !text.chars().any(char::is_control),
                    "invalid zone name"
                );
                self.panel.zone_view.name = Some(text);
                self.panel.edit = None;
                self.panel.cursor = Some(crate::controls::MapCursor {
                    at: self.mission.world.player(),
                    area: true,
                    anchor: None,
                    edge: None,
                    dz: 0,
                    fast: false,
                    other_lines: false,
                });
                Ok(None)
            }
            Deed::Area(a, b) => {
                let name = self
                    .panel
                    .zone_view
                    .name
                    .as_deref()
                    .context("missing zone name")?;
                if name.is_empty() {
                    return Ok(Some(Deed::Area(a, b)));
                }
                Ok(Some(Deed::Text {
                    field: CREATE.into(),
                    text: serde_json::to_string(&(a, b, name))?,
                }))
            }
            deed => Ok(Some(deed)),
        }
    }
}

pub(super) fn name() -> Step {
    Step::Text {
        field: NEW_NAME,
        label: (
            "영역 이름 (비우면 종류 이름)",
            "Zone name (blank uses the type)",
        ),
        text: String::new(),
        limit: ZONE_NAME_LIMIT,
    }
}

pub(super) fn named_zone(game: &mut Session, kind: &str, text: &str) -> Result<Step> {
    let (a, b, name): (Point, Point, String) = serde_json::from_str(text)?;
    ensure!(!name.is_empty(), "blank zone name");
    let world = &mut game.mission.world;
    let id = world.add_loot_zone(kind, a, b)?;
    world.rename_loot_zone(id, &name)?;
    Ok(report(game, id, "새 영역", "New zone"))
}

/// Exchange two visible zones without reordering hidden floors between them.
pub(super) fn reorder(world: &mut World, id: u64, up: bool) -> Result<bool> {
    let mut own: Vec<_> = world.loot_zones().filter(|z| z.yours()).collect();
    if up {
        own.reverse();
    }
    let Some(at) = own.iter().position(|z| z.id() == id && near(world, z)) else {
        return Ok(false);
    };
    let Some((gap, other)) = own[at + 1..]
        .iter()
        .enumerate()
        .find(|(_, z)| near(world, z))
        .map(|(i, zone)| (i, zone.id()))
    else {
        return Ok(false);
    };
    for _ in 0..=gap {
        world.move_loot_zone(id, up)?;
    }
    for _ in 0..gap {
        world.move_loot_zone(other, !up)?;
    }
    Ok(true)
}

pub(super) fn move_zone(game: &mut Session, zone: &LootZone, from: Point) -> Result<Step> {
    let world = &mut game.mission.world;
    let [lo, hi] = zone.corners();
    let size = |i: usize| u16::try_from(hi[i].abs_diff(lo[i])).ok();
    let to = Point {
        x: size(0)
            .and_then(|n| from.x.checked_add(n))
            .context("zone too wide")?,
        y: size(1)
            .and_then(|n| from.y.checked_add(n))
            .context("zone too tall")?,
    };
    let old = world.zone_square(from).context("invalid zone corner")?;
    if old.at == lo && old.map.as_deref() == zone.map() {
        return Ok(Step::Free);
    }
    world.place_loot_zone(zone.id(), from, to)?;
    Ok(report(game, zone.id(), "영역 옮김", "Zone moved"))
}
