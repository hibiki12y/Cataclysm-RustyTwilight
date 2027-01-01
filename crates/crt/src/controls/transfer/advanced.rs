//! BN's two-pane inventory. Choosing a place only changes the displayed pane.
//! A confirmed move is recorded by physical stack and resolved destination.
use std::{cmp::Reverse, mem};

use crate::{
    controls::{
        items::matches_filter,
        panels::{Edit, Page, FILTER_LIMIT},
        PanelMenu, Sort,
    },
    view::panels::selected,
};
use crt_core::{gates, ItemInstance, NearbyPlace, PickupRule};
use serde::{Deserialize, Serialize};

use super::{
    moves::{Moves, Source},
    *,
};

mod nearby;
pub(crate) use nearby::Nearby;

#[cfg(test)]
mod tests;

const BATCH: &str = "batch";
const NEARBY_MOVE: &str = "nearby_move";
const NEARBY_BATCH: &str = "nearby_batch";
const AMOUNT: &str = "amount";
const ALL: &str = "all";
const DEST_ONE: &str = "destination";
const DEST_STACK: &str = "destination_stack";
const DEST_AMOUNT: &str = "destination_amount";
const DEST_ALL: &str = "destination_all";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub(crate) enum Area {
    Inventory,
    Around,
    Ground(u8),
    Cargo(u8),
}

impl Area {
    fn valid(self) -> bool {
        matches!(
            self,
            Self::Inventory | Self::Around | Self::Ground(1..=9) | Self::Cargo(1..=9)
        )
    }

    pub(crate) fn key(self) -> String {
        match self {
            Self::Inventory => "i".into(),
            Self::Around => "a".into(),
            Self::Ground(n) => n.to_string(),
            Self::Cargo(n) => format!("v{n}"),
        }
    }

    fn from_key(key: &str) -> Result<Self> {
        match key.as_bytes() {
            b"i" => Ok(Self::Inventory),
            b"a" => Ok(Self::Around),
            [n @ b'1'..=b'9'] => Ok(Self::Ground(n - b'0')),
            [b'v', n @ b'1'..=b'9'] => Ok(Self::Cargo(n - b'0')),
            _ => bail!("invalid inventory area"),
        }
    }
}

/// The active pane's cursor and filter use the ordinary panel fields. The
/// other pane keeps its own copy so switching twice restores the selection.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct TransferMenu {
    pub right: bool,
    pub active: Area,
    pub other: Area,
    pub sort: Sort,
    pub other_sort: Sort,
    pub other_filter: String,
    other_row: Option<u64>,
    pub before_filter: Option<String>,
}

impl Default for TransferMenu {
    fn default() -> Self {
        Self {
            right: false,
            active: Area::Ground(5),
            other: Area::Inventory,
            sort: Sort::Name,
            other_sort: Sort::Name,
            other_filter: String::new(),
            other_row: None,
            before_filter: None,
        }
    }
}

impl PanelMenu {
    /// A checkpoint written before the two panes can contain a pending
    /// legacy cursor or text request. Finish that request on its own terms.
    pub(in crate::controls) fn open_transfer(&mut self, game: &Session) {
        if self.id == PANEL.id
            && game.mission.scenario_world()
            && self.transfer.is_none()
            && self.cursor.is_none()
            && self.edit.is_none()
        {
            self.transfer = Some(Box::default());
            self.row = None;
        }
    }

    pub(in crate::controls) fn valid_transfer(&self, game: &Session) -> bool {
        let Some(panes) = self.transfer.as_deref() else {
            return true;
        };
        let valid_text =
            |text: &str| text.len() <= FILTER_LIMIT && !text.contains(char::is_control);
        let item = |row: u64| row != 0 && row % 2 == 0;
        if self.id != PANEL.id
            || !game.mission.scenario_world()
            || self.cursor.is_some()
            || !panes.active.valid()
            || !panes.other.valid()
            || panes.active == panes.other
            || !valid_text(&panes.other_filter)
            || !self
                .row
                .into_iter()
                .chain(panes.other_row)
                .all(|id| id % 2 == 0)
            || panes
                .before_filter
                .as_ref()
                .is_some_and(|text| !valid_text(text))
            || panes.before_filter.is_some() != self.edit.as_ref().is_some_and(Edit::is_filter)
        {
            return false;
        }
        let present = |row: u64| {
            item(row)
                && panes
                    .groups(&Nearby::new(&game.mission.world), &self.filter, false)
                    .iter()
                    .any(|(_, ids)| ids[0] == row / 2)
        };
        match self.pages.as_slice() {
            [] => self.edit.as_ref().map_or(true, |edit| {
                edit.is_filter()
                    || self.row.is_some_and(present)
                        && match edit.field.as_str() {
                            AMOUNT | ALL => panes.other != Area::Around,
                            DEST_ONE | DEST_STACK | DEST_AMOUNT | DEST_ALL => {
                                panes.other == Area::Around
                            }
                            _ => false,
                        }
            }),
            [page] => page.key == 1 && self.edit.is_none() && present(page.row),
            _ => false,
        }
    }

    fn swap_transfer_panes(&mut self) {
        let Some(panes) = self.transfer.as_deref_mut() else {
            return;
        };
        mem::swap(&mut panes.active, &mut panes.other);
        mem::swap(&mut panes.sort, &mut panes.other_sort);
        mem::swap(&mut self.row, &mut panes.other_row);
        mem::swap(&mut self.filter, &mut panes.other_filter);
    }
}

pub(crate) fn item(world: &World, id: u64) -> Option<ItemInstance> {
    world.instance(id).or_else(|| world.cargo_item(id))
}

fn matches(world: &World, id: u64, filter: &str) -> bool {
    filter.trim().is_empty() || item(world, id).is_some_and(|it| matches_filter(world, it, filter))
}

impl TransferMenu {
    pub(crate) fn groups(
        &self,
        nearby: &Nearby,
        filter: &str,
        other: bool,
    ) -> Vec<(NearbyPlace, Vec<u64>)> {
        let (area, opposite, sort, filter) = if other {
            (
                self.other,
                self.active,
                self.other_sort,
                self.other_filter.as_str(),
            )
        } else {
            (self.active, self.other, self.sort, filter)
        };
        let mut rows: Vec<_> = nearby
            .sources(area, opposite)
            .into_iter()
            .flat_map(|place| {
                let world = nearby.view(place);
                world
                    .place_groups(place.place)
                    .into_iter()
                    .filter(move |ids| matches(world, ids[0], filter))
                    .map(move |ids| (place, ids))
            })
            .collect();
        // Both languages must traverse the same physical ids on the server.
        match sort {
            Sort::Id => rows.sort_by_key(|(_, ids)| ids[0]),
            Sort::Name => rows.sort_by_cached_key(|(place, ids)| {
                let world = nearby.view(*place);
                item(world, ids[0]).map(|it| {
                    world
                        .item_definition(it.kind)
                        .map_or(world.item_id(it.kind), |def| &def.name)
                        .to_lowercase()
                })
            }),
            Sort::Weight | Sort::Volume => rows.sort_by_cached_key(|(place, ids)| {
                let world = nearby.view(*place);
                Reverse(
                    ids.iter()
                        .map(|&id| {
                            let (weight, volume) =
                                world.transfer_dimensions(id, world.item_units(id));
                            if sort == Sort::Weight {
                                weight
                            } else {
                                volume
                            }
                        })
                        .fold(0_u64, u64::saturating_add),
                )
            }),
        }
        rows
    }

    fn select(&self, world: &World, key: char) -> Result<Area> {
        match key {
            'i' => Ok(Area::Inventory),
            'a' => Ok(Area::Around),
            'v' => Nearby::new(world)
                .toggled(self.active)
                .ok_or_else(|| said(no_hold_there())),
            '1'..='9' => Nearby::new(world).select(key as u8 - b'0', self.other),
            _ => bail!("no such inventory area"),
        }
    }
}

fn prompt(field: &str) -> Edit {
    let (ko, en, limit) = match field {
        AMOUNT => ("옮길 수량", "Quantity to move", 10),
        ALL => (
            "표시된 물품 모두 이동 · Y로 확인",
            "Move all shown items · type Y to confirm",
            1,
        ),
        DEST_ONE | DEST_STACK => (
            "목적지 · 1–9 바닥, v1–v9 화물칸",
            "Destination · 1–9 ground, v1–v9 cargo",
            2,
        ),
        DEST_AMOUNT => (
            "수량과 목적지 · 예시 2 5, 2 v6",
            "Quantity and destination · e.g. 2 5 or 2 v6",
            13,
        ),
        DEST_ALL => (
            "표시된 물품 모두 이동 · Y와 목적지 (Y 5, Y v6)",
            "Move all shown items · Y and destination (Y 5 or Y v6)",
            4,
        ),
        _ => unreachable!(),
    };
    Edit {
        field: field.to_owned(),
        label: [ko.into(), en.into()],
        text: String::new(),
        limit,
    }
}

pub(crate) fn prompt_kind(edit: &Edit) -> &'static str {
    match edit.field.as_str() {
        AMOUNT => AMOUNT,
        ALL => ALL,
        DEST_ONE | DEST_STACK => DEST_ONE,
        DEST_AMOUNT => DEST_AMOUNT,
        DEST_ALL => DEST_ALL,
        _ => "filter",
    }
}

impl Session<'_> {
    pub(in crate::controls) fn transfer_action(&mut self, row: u64, action: char) -> Result<()> {
        let menu = &mut self.panel;
        let panes = menu
            .transfer
            .as_deref_mut()
            .context("not an advanced inventory")?;
        ensure!(menu.pages.is_empty(), "close item details first");
        match action {
            'h' | 'l' => {
                if panes.right != (action == 'l') {
                    panes.right = !panes.right;
                    menu.swap_transfer_panes();
                }
            }
            'i' | 'a' | '1'..='9' | 'v' => {
                let area = panes.select(&self.mission.world, action)?;
                if panes.other == area {
                    menu.swap_transfer_panes();
                } else if panes.active != area {
                    panes.active = area;
                    menu.row = None;
                }
            }
            'x' => menu.filter.clear(),
            'o' => {
                panes.sort = match panes.sort {
                    Sort::Name => Sort::Weight,
                    Sort::Weight => Sort::Volume,
                    Sort::Volume => Sort::Id,
                    Sort::Id => Sort::Name,
                };
            }
            _ => {
                let target = panes.other;
                let current = selected(self).context("select an item first")?;
                ensure!(
                    row == current || action == 'z' && row == 0,
                    "select that item first"
                );
                let field = match (action, target) {
                    ('e', _) => {
                        self.panel.pages.push(Page { key: 1, row });
                        self.panel.row = None;
                        return Ok(());
                    }
                    ('u' | 'n', _) => return self.choose(PANEL.id, row, Deed::Act(action)),
                    ('z', Area::Around) => DEST_ALL,
                    ('z', _) => ALL,
                    ('m', Area::Around) => DEST_AMOUNT,
                    ('m', _) => AMOUNT,
                    ('.', Area::Around) => DEST_ONE,
                    ('g', Area::Around) => DEST_STACK,
                    ('.' | 'g', _) => return self.move_group(row, action, target, None),
                    _ => bail!("invalid inventory action"),
                };
                self.panel.row = Some(current);
                self.panel.edit = Some(prompt(field));
            }
        }
        Ok(())
    }

    pub(in crate::controls) fn transfer_entry(&mut self, row: u64, deed: Deed) -> Result<()> {
        let Deed::Text { field, text } = deed else {
            bail!("expected an inventory quantity")
        };
        let panes = self
            .panel
            .transfer
            .as_deref()
            .context("not an advanced inventory")?;
        ensure!(selected(self) == Some(row), "select an item first");
        let mut words = text.split_whitespace();
        let count = match field.as_str() {
            AMOUNT | DEST_AMOUNT => {
                let count = words.next().context("missing quantity")?;
                ensure!(
                    count.bytes().all(|b| b.is_ascii_digit()),
                    "invalid quantity"
                );
                let n = count.parse::<u32>()?;
                ensure!(n > 0, "invalid quantity");
                Some(n)
            }
            ALL | DEST_ALL => {
                ensure!(matches!(words.next(), Some("y" | "Y")), "confirm with Y");
                None
            }
            DEST_ONE | DEST_STACK => None,
            _ => bail!("unknown inventory prompt"),
        };
        let target = if panes.other == Area::Around {
            let area = Area::from_key(words.next().context("missing destination")?)?;
            ensure!(
                matches!(area, Area::Ground(_) | Area::Cargo(_)),
                "select a destination square"
            );
            area
        } else {
            panes.other
        };
        ensure!(words.next().is_none(), "unexpected inventory input");
        if matches!(field.as_str(), ALL | DEST_ALL) {
            let text = format!(
                "{} {} {}",
                panes.active.key(),
                target.key(),
                self.panel.filter
            );
            return self.choose(
                PANEL.id,
                row,
                Deed::Text {
                    field: NEARBY_BATCH.into(),
                    text,
                },
            );
        }
        let action = if field == DEST_ONE { '.' } else { 'g' };
        self.move_group(row, action, target, count)
    }

    fn move_group(
        &mut self,
        row: u64,
        action: char,
        target: Area,
        count: Option<u32>,
    ) -> Result<()> {
        ensure!(row != 0 && row % 2 == 0, "choose an item, not an area");
        let nearby = Nearby::new(&self.mission.world);
        let (from, _) = nearby.group(row)?;
        let to = nearby.place(target).ok_or_else(|| said(cannot_put()))?;
        if from.edge.is_some() || to.edge.is_some() {
            let source = nearby.area(from).context("no such source")?;
            let amount = if action == '.' {
                "one".into()
            } else {
                count.map_or_else(|| "all".into(), |n| n.to_string())
            };
            let text = format!("{} {} {amount}", source.key(), target.key());
            return self.choose(
                PANEL.id,
                row,
                Deed::Text {
                    field: NEARBY_MOVE.into(),
                    text,
                },
            );
        }
        let key = if target == Area::Inventory {
            "b".to_owned()
        } else {
            target.key()
        };
        // In BN Enter moves one physical item, including all charges of a
        // counted pack. The quantity prompt can split a pack into charges.
        let count = if action == '.' {
            Some(self.mission.world.item_units(row / 2))
        } else {
            count
        };
        let text = count.map_or_else(|| key.clone(), |n| format!("{n} {key}"));
        self.choose(
            PANEL.id,
            row,
            Deed::Text {
                field: MOVE.into(),
                text,
            },
        )
    }
}

/// Invoked by both live play and replay without consulting a menu.
pub(super) fn perform(game: &mut Session, row: u64, deed: &Deed) -> Option<Result<Step>> {
    match deed {
        Deed::Act(key @ ('u' | 'n')) => Some(toggle(game, row, *key)),
        Deed::Text { field, text } if field == NEARBY_MOVE => Some(nearby_move(game, row, text)),
        Deed::Text { field, text } if matches!(field.as_str(), BATCH | NEARBY_BATCH) => {
            Some(batch(game, row, text, field == NEARBY_BATCH))
        }
        _ => None,
    }
}

fn toggle(game: &mut Session, row: u64, key: char) -> Result<Step> {
    ensure!(game.mission.scenario_world(), "not a scenario");
    let world = &mut game.mission.world;
    ensure!(world.in_wave(gates::UI_PICKUP_RULES), "no item rules");
    let nearby = Nearby::new(world);
    let (from, ids) = nearby.group(row)?;
    let source = nearby.view(from);
    if key == 'u' {
        let favorite = !source.item_favorite(ids[0]);
        world.set_nearby_favorite(from, &ids, favorite)?;
    } else {
        let kind = item(source, ids[0]).context("item is gone")?.kind;
        let pattern = world.item_id(kind).to_owned();
        let start = world.global_pickup_rule_count();
        if let Some(index) = world.pickup_rules()[start..]
            .iter()
            .position(|r| r.pattern == pattern && r.enabled && !r.exclude)
        {
            world.remove_pickup_rule(start + index)?;
        } else {
            world.add_pickup_rule(PickupRule {
                pattern,
                enabled: true,
                exclude: false,
            })?;
        }
    }
    Ok(Step::Changed)
}

/// The pane is absent during replay. Resolve both endpoints from the
/// survivor's current position and require this same stack on that square.
fn nearby_move(game: &mut Session, row: u64, text: &str) -> Result<Step> {
    ensure!(game.mission.scenario_world(), "not a scenario");
    let asks = game.asks_about_transfers();
    let world = &mut game.mission.world;
    let mut fields = text.split(' ');
    let area = Area::from_key(fields.next().context("missing source")?)?;
    let target = Area::from_key(fields.next().context("missing destination")?)?;
    let amount = fields.next().context("missing amount")?;
    ensure!(fields.next().is_none(), "unexpected inventory input");
    let nearby = Nearby::new(world);
    let (from, ids) = nearby.group(row)?;
    let to = nearby.place(target).ok_or_else(|| said(cannot_put()))?;
    ensure!(nearby.area(from) == Some(area), "source has changed");
    ensure!(
        from.edge.is_some() || to.edge.is_some(),
        "not a neighboring transfer"
    );
    if from == to {
        return Err(said(same_place()));
    }
    let what = match amount {
        "one" => What::Items {
            ids: &ids,
            amount: Some(nearby.view(from).item_units(ids[0])),
        },
        "all" => What::Items {
            ids: &ids,
            amount: None,
        },
        n => What::Items {
            ids: &ids,
            amount: Some(n.parse()?),
        },
    };
    world
        .check_transfer_nearby(from, to)
        .map_err(|_| said(cannot_put()))?;
    if asks {
        let What::Items { ids, amount } = what else {
            bail!("no such items");
        };
        let source = Source::new(nearby.view(from), from, ids.to_vec(), amount)?;
        return moves::go_on(game, Moves::new(to, [source]), Default::default());
    }
    let report = world.transfer_nearby(from, what, to)?;
    finish(game, to, report)
}

fn finish(game: &mut Session, to: NearbyPlace, report: TransferReport) -> Result<Step> {
    if report.moved == 0 {
        return Err(said(stayed(report)));
    }
    game.tell(crate::view::transfer::moved_nearby(
        &game.mission.world,
        to,
        report,
    ));
    Ok(
        if report.reason == Some(crt_core::TransferStays::Interrupted) {
            Step::Then(crate::controls::panels::After::Map)
        } else {
            Step::Changed
        },
    )
}

fn batch(game: &mut Session, row: u64, text: &str, include_edges: bool) -> Result<Step> {
    ensure!(game.mission.scenario_world(), "not a scenario");
    let asks = game.asks_about_transfers();
    let world = &mut game.mission.world;
    let mut fields = text.splitn(3, ' ');
    let area = Area::from_key(fields.next().context("missing source")?)?;
    let target = Area::from_key(fields.next().context("missing destination")?)?;
    let filter = fields.next().context("missing filter")?;
    ensure!(filter.len() <= FILTER_LIMIT, "invalid filter");
    let nearby = if include_edges {
        Nearby::new(world)
    } else {
        Nearby::local(world)
    };
    let to = nearby.place(target).ok_or_else(|| said(cannot_put()))?;
    let (from, _) = nearby.group(row)?;
    let sources = nearby.sources(area, target);
    ensure!(
        sources.contains(&from) && matches(nearby.view(from), row / 2, filter),
        "missing source"
    );
    if from == to {
        return Err(said(same_place()));
    }
    // Freeze only the visible IDs. A moved item must never be picked up
    // again when processing the next source, even across a map boundary.
    let mut moves = Vec::new();
    let mut pending = 0_u32;
    for place in sources {
        let view = nearby.view(place);
        let ids: Vec<_> = view
            .place_items(place.place)
            .into_iter()
            .filter(|&id| {
                matches(view, id, filter) && (place.place != Place::Bag || !view.item_favorite(id))
            })
            .collect();
        if !ids.is_empty() {
            world
                .check_transfer_nearby(place, to)
                .map_err(|_| said(cannot_put()))?;
            let units = ids
                .iter()
                .map(|&id| view.item_units(id))
                .fold(0_u32, u32::saturating_add);
            pending = pending.saturating_add(units);
            moves.push((place, ids, units));
        }
    }
    if asks {
        let sources = moves.into_iter().map(|(from, mut ids, _)| {
            let view = nearby.view(from);
            if from.place != Place::Bag && filter.trim().is_empty() {
                ids = view.loose_items(from.place);
            }
            Source::new(view, from, ids, None)
        });
        let sources = sources.collect::<Result<Vec<_>>>()?;
        return moves::go_on(game, Moves::new(to, sources), Default::default());
    }
    let mut total = TransferReport::default();
    let here = world.player();
    for (place, ids, units) in moves {
        pending = pending.saturating_sub(units);
        let what = if place.place != Place::Bag && filter.trim().is_empty() {
            What::Everything
        } else {
            What::Items {
                ids: &ids,
                amount: None,
            }
        };
        let report = if include_edges {
            world.transfer_nearby(place, what, to)?
        } else {
            world.transfer(place.place, what, to.place)?
        };
        total.add(report);
        if world.hp() == 0
            || world.player() != here
            || report.reason == Some(crt_core::TransferStays::Interrupted)
        {
            if include_edges {
                total.left = total.left.saturating_add(pending);
                total.reason = Some(crt_core::TransferStays::Interrupted);
            }
            break;
        }
    }
    finish(game, to, total)
}
