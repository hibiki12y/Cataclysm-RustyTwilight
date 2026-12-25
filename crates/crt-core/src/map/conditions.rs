//! A BN world records the *current* intensity and age of each field. A
//! negative age is a delay, not elapsed mapgen time. Keep the loaded values
//! separate from the initial placements used by generated buildings.
use super::{Cell, FieldKind, Map, Point};
use crate::{Catalog, Device};
use anyhow::{ensure, Result};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Conditions {
    pub fields: Vec<LoadedField>,
    pub batteries: Vec<Bank>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub devices: Vec<ActiveTile>,
}

/// What BN's first update after a load starts from: the saved clock and the
/// saved parameters of one active tile. Batteries are `Bank`s instead.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct ActiveTile {
    pub position: Point,
    pub last: i32,
    pub state: TileState,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub(crate) enum TileState {
    Solar {
        power: u32,
    },
    Wind {
        power: u32,
    },
    Charger {
        power: u32,
    },
    Steady {
        power: i32,
        every: u32,
        next: Option<String>,
    },
    Watcher {
        min_power: i32,
        next: Option<String>,
    },
    Countdown {
        ticks: i32,
        timer: u32,
        next: Option<String>,
    },
    /// Absolute squares of vehicle pivots, as saved.
    Connector {
        vehicles: Vec<[i32; 3]>,
    },
    GridLink {
        linked: bool,
        paused: bool,
        target: Option<Target>,
    },
    Portal {
        linked: bool,
        bionic_tap: bool,
        one_way: bool,
        load_radius: i32,
        item_flag: Option<String>,
        special: Option<String>,
        target: Option<Target>,
    },
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Target {
    /// Empty for the main dimension.
    pub dimension: String,
    pub position: [i32; 3],
}

impl TileState {
    /// Portals and links to other grids are records without a function.
    pub fn is_link(&self) -> bool {
        matches!(self, Self::GridLink { .. } | Self::Portal { .. })
    }

    pub fn kind(&self) -> &'static str {
        match self {
            Self::Solar { .. } => "solar",
            Self::Wind { .. } => "wind",
            Self::Charger { .. } => "charger",
            Self::Steady { .. } => "steady_consumer",
            Self::Watcher { .. } => "charge_watcher",
            Self::Countdown { .. } => "countdown",
            Self::Connector { .. } => "vehicle_connector",
            Self::GridLink { .. } => "grid_link",
            Self::Portal { .. } => "portal",
        }
    }

    fn valid(&self) -> bool {
        let text = |s: &str| s.len() <= 256 && !s.chars().any(char::is_control);
        let next = |n: &Option<String>| n.as_deref().map_or(true, |s| !s.is_empty() && text(s));
        let target = |linked: bool, t: &Option<Target>| {
            linked == t.is_some() && t.as_ref().map_or(true, |t| text(&t.dimension))
        };
        match self {
            Self::Solar { .. } | Self::Wind { .. } | Self::Charger { .. } => true,
            Self::Steady { next: n, .. }
            | Self::Watcher { next: n, .. }
            | Self::Countdown { next: n, .. } => next(n),
            Self::Connector { vehicles } => vehicles.len() <= 256,
            Self::GridLink {
                linked, target: t, ..
            } => target(*linked, t),
            Self::Portal {
                linked,
                item_flag,
                special,
                target: t,
                ..
            } => target(*linked, t) && next(item_flag) && next(special),
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct LoadedField {
    pub position: Point,
    pub kind: FieldKind,
    pub intensity: u8,
    pub age: i32,
}

impl LoadedField {
    pub fn key(&self) -> (u16, u16, FieldKind) {
        (self.position.y, self.position.x, self.kind)
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Bank {
    pub position: Point,
    pub stored: u32,
    pub capacity: u32,
}

impl Conditions {
    pub fn validate(&self, saved: impl Fn(Point) -> bool) -> Result<()> {
        ensure!(
            self.fields.windows(2).all(|w| w[0].key() < w[1].key())
                && self.fields.iter().all(|f| f.intensity > 0
                    && (f.intensity <= 3 || !f.kind.classic())
                    && saved(f.position)),
            "invalid or repeated BN field"
        );
        let mut occupied = BTreeSet::new();
        ensure!(
            self.batteries.iter().all(|bank| saved(bank.position)
                && occupied.insert(bank.position)
                && bank.capacity > 0
                && bank.stored <= bank.capacity),
            "invalid or repeated BN storage battery"
        );
        ensure!(
            self.devices
                .windows(2)
                .all(|w| (w[0].position.y, w[0].position.x) < (w[1].position.y, w[1].position.x))
                && self.devices.iter().all(|tile| saved(tile.position)
                    && !occupied.contains(&tile.position)
                    && tile.state.valid()),
            "invalid or repeated BN active furniture"
        );
        Ok(())
    }

    pub fn stored_kj(&self) -> u64 {
        self.batteries.iter().map(|b| u64::from(b.stored)).sum()
    }

    pub fn field(&self, p: Point, kind: FieldKind) -> Option<&LoadedField> {
        let i = self
            .fields
            .binary_search_by_key(&(p.y, p.x, kind), LoadedField::key)
            .ok()?;
        self.fields.get(i)
    }

    /// The fields that rule wave 1 no longer drops from an import.
    pub fn has_wave_1_fields(&self) -> bool {
        use FieldKind::{ColdAir, Fog, Water};
        self.fields
            .iter()
            .any(|f| !f.kind.classic() || matches!(f.kind, ColdAir | Fog | Water))
    }

    /// Squares that a survivor should not step on. Stains do not count.
    pub fn harmful<'c>(&'c self, data: &'c Catalog) -> impl Iterator<Item = Point> + 'c {
        self.fields
            .iter()
            .filter(|f| f.kind.classic() || data.climate.fields[&f.kind].harms(f.intensity))
            .map(|f| f.position)
    }

    pub fn allows(&self, kind: FieldKind) -> bool {
        self.fields.iter().any(|f| f.kind == kind)
    }
}

impl Map<'_> {
    pub(crate) fn set_conditions(&mut self, state: &Conditions) -> Result<()> {
        for bank in &state.batteries {
            let device = self
                .at(bank.position)
                .and_then(|Cell { furniture, .. }| furniture)
                .and_then(|f| f.site.device.as_ref());
            ensure!(
                matches!(device, Some(Device::Battery { capacity }) if *capacity == bank.capacity),
                "BN storage battery missing or capacity changed at {},{}",
                bank.position.x,
                bank.position.y
            );
        }
        // Records of portals and grid links stay on whatever BN saved
        // them; everything else runs as the furniture of its square.
        for tile in state.devices.iter().filter(|t| !t.state.is_link()) {
            let furniture = self.at(tile.position).and_then(|c| c.furniture);
            let known = match &tile.state {
                TileState::Steady { next, .. }
                | TileState::Watcher { next, .. }
                | TileState::Countdown { next, .. } => next.as_deref().map_or(true, |id| {
                    id == "f_null" || self.catalog().furniture(id).is_some()
                }),
                _ => true,
            };
            ensure!(
                known && furniture.and_then(|f| f.site.active_kind()) == Some(tile.state.kind()),
                "BN active furniture missing or changed at {},{}",
                tile.position.x,
                tile.position.y
            );
        }
        let rules = &self.catalog().climate.fields;
        ensure!(
            state
                .fields
                .iter()
                .all(|f| f.intensity <= rules[&f.kind].levels()),
            "invalid BN field intensity"
        );
        self.conditions = Some(std::sync::Arc::new(state.clone()));
        Ok(())
    }
}
