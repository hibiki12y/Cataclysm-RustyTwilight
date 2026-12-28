//! BN partitions the V item list twice. High priority wins an overlap,
//! and each band preserves the underlying category or distance order.
use std::collections::BTreeSet;

use serde::Serialize;

use super::{Key, NearbyTab, LIST_ITEMS};
use crate::{
    controls::{items, panels::Edit, PanelMenu, ScenarioControls, Session},
    view::{
        names,
        panels::{ListPanel, PanelRow},
        screen, Language,
    },
};

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Priority {
    High,
    Low,
}

impl Priority {
    pub(in crate::controls) const MAX_CHARS: usize = 256;
    const HIGH: &'static str = "nearby-high";
    const LOW: &'static str = "nearby-low";

    pub(in crate::controls) fn action(key: char) -> Option<Self> {
        match key {
            '+' => Some(Self::High),
            '-' => Some(Self::Low),
            _ => None,
        }
    }

    pub(in crate::controls) fn field(field: &str) -> Option<Self> {
        match field {
            Self::HIGH => Some(Self::High),
            Self::LOW => Some(Self::Low),
            _ => None,
        }
    }

    pub(in crate::controls) fn valid_query(query: &str) -> bool {
        query.chars().count() <= Self::MAX_CHARS && !query.contains(screen::unprintable)
    }

    pub(in crate::controls) fn edit(self, controls: &ScenarioControls) -> Edit {
        let (field, ko, en, query) = match self {
            Self::High => (
                Self::HIGH,
                "높은 우선순위",
                "High priority",
                &controls.nearby_high,
            ),
            Self::Low => (
                Self::LOW,
                "낮은 우선순위",
                "Low priority",
                &controls.nearby_low,
            ),
        };
        Edit {
            field: field.into(),
            label: [ko.into(), en.into()],
            text: query.clone(),
            limit: Self::MAX_CHARS * 4,
        }
    }

    pub(in crate::controls) fn valid_editor(self, menu: &PanelMenu, edit: &Edit) -> bool {
        menu.id == LIST_ITEMS.id
            && menu.pages.is_empty()
            && matches!(menu.nearby_tab, None | Some(NearbyTab::Items))
            && edit.limit == Self::MAX_CHARS * 4
            && edit.label == self.edit(&ScenarioControls::default()).label
            && Self::valid_query(&edit.text)
    }

    pub(in crate::controls) fn commit(self, controls: &mut ScenarioControls, text: &str) {
        let query = match self {
            Self::High => &mut controls.nearby_high,
            Self::Low => &mut controls.nearby_low,
        };
        text.trim().clone_into(query);
    }
}

/// The first search term of a V row is its observed item type or corpse
/// species. A signed edge coordinate is never an index into the local world.
fn matches(game: &Session, row: &PanelRow, query: &str) -> bool {
    let world = &game.mission.world;
    let data = world.map().catalog();
    let Some(id) = row.terms.first() else {
        return false;
    };
    let (kind, name) = match Key::read(row.id) {
        Some(Key::Item(instance)) => (data.item_kind(id), names::label(world, instance)),
        Some(Key::EdgeItem(_)) => (data.item_kind(id), None),
        Some(Key::Body(_) | Key::EdgeBody(_)) => {
            let en = Language::En.monster_name_by_id(data, id);
            let ko = crate::translate::Tongue::bundled_korean().monster_name_by_id(data, id);
            (
                data.item_kind("corpse"),
                Some(format!("{id}\n{en} corpse\n{ko} 시체")),
            )
        }
        _ => return false,
    };
    kind.is_some_and(|kind| {
        items::matches_visible_type(world, kind, name.as_deref().unwrap_or(""), query)
    })
}

/// Keep the ordinary substring search across displayed names, bearings,
/// quantities and details. Explicit item expressions share the priority matcher.
pub(crate) fn item_expression(
    game: &Session,
    list: &ListPanel,
    query: &str,
) -> Option<BTreeSet<u64>> {
    if list.id != LIST_ITEMS.id || !list.whole.contains(&'o') {
        return None;
    }
    let selector = query
        .split_once(':')
        .is_some_and(|(prefix, _)| matches!(prefix, "c" | "m" | "M" | "q" | "b" | "d" | "n" | "k"));
    (selector || query.contains(',') || query.starts_with('-')).then(|| {
        list.rows
            .iter()
            .filter(|row| matches(game, row, query))
            .map(|row| row.id)
            .collect()
    })
}

pub(super) fn order_items(game: &Session, rows: &mut [PanelRow]) {
    let high = &game.scenario_controls.nearby_high;
    let low = &game.scenario_controls.nearby_low;
    if high.is_empty() && low.is_empty() {
        return;
    }
    for row in rows.iter_mut() {
        row.priority = if !high.is_empty() && matches(game, row, high) {
            Some(Priority::High)
        } else if !low.is_empty() && matches(game, row, low) {
            Some(Priority::Low)
        } else {
            None
        };
    }
    rows.sort_by_key(|row| match row.priority {
        Some(Priority::High) => 0,
        None => 1,
        Some(Priority::Low) => 2,
    });
}
