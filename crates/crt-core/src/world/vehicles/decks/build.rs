//! Building on vehicles with decks: where BN lets a part be mounted, and how
//! a deck begins and ends.
use super::on_top;
use crate::{
    world::{
        gates,
        vehicles::{
            fittings::{permit, refusal},
            PartDefinition, State, Vehicle, NO_PACKAGE,
        },
        World,
    },
    Point,
};
use anyhow::{ensure, Context, Result};
use std::collections::BTreeSet;

/// Whether the frames of all decks hang together. A frame touches the ones
/// beside it, and the ones right above and below.
pub(in crate::world::vehicles) fn joined<'v>(decks: impl IntoIterator<Item = &'v Vehicle>) -> bool {
    let mut cells: BTreeSet<_> = decks
        .into_iter()
        .flat_map(|deck| {
            let level = i16::from(deck.level());
            deck.parts
                .iter()
                .map(move |p| (level, p.offset[0], p.offset[1]))
        })
        .collect();
    let Some(first) = cells.pop_first() else {
        return false;
    };
    let mut check = vec![first];
    while let Some((level, x, y)) = check.pop() {
        let beside = [
            Some((level - 1, x, y)),
            Some((level + 1, x, y)),
            x.checked_sub(1).map(|x| (level, x, y)),
            x.checked_add(1).map(|x| (level, x, y)),
            y.checked_sub(1).map(|y| (level, x, y)),
            y.checked_add(1).map(|y| (level, x, y)),
        ];
        check.extend(beside.into_iter().flatten().filter(|c| cells.remove(c)));
    }
    cells.is_empty()
}

impl State {
    /// [`joined`] for all decks of the vehicle that `v` belongs to.
    pub(in crate::world::vehicles) fn frames_joined(&self, v: &Vehicle) -> bool {
        if v.has_decks() {
            joined(self.decks(v.id))
        } else {
            joined([v])
        }
    }
}

impl World<'_> {
    /// [`joined`] for a vehicle after a change of the deck `v`.
    pub(in crate::world::vehicles) fn stays_joined(&self, v: &Vehicle) -> bool {
        let others = self.decks(v.base()).filter(|deck| deck.id != v.id);
        joined(others.chain((!v.parts.is_empty()).then_some(v)))
    }

    /// Whether the survivor can work on this deck: it is on this floor, or
    /// right above or below the deck that is.
    pub fn deck_in_reach(&self, v: &Vehicle) -> bool {
        self.nearby(v)
            || v.has_decks()
                && self
                    .decks(v.base())
                    .any(|deck| deck.level().abs_diff(v.level()) == 1 && self.nearby(deck))
    }

    /// The same for one mount of the deck.
    pub(in crate::world::vehicles) fn mount_in_reach(&self, v: &Vehicle, at: Point) -> bool {
        if v.zone == self.active_zone() {
            return self.can_access_items(at);
        }
        self.player.x.abs_diff(at.x) <= 1 && self.player.y.abs_diff(at.y) <= 1
    }

    /// Whether the survivor stands where work is possible on the vehicle: beside it, or
    /// on an upper deck, which nobody can leave to stand beside it.
    pub fn off_the_vehicle(&self, v: &Vehicle) -> bool {
        self.boarded_vehicle()
            .map_or(true, |on| on.is_upper_deck() && on.base() == v.base())
    }

    /// Whether vehicles of this game can have several decks.
    pub fn vehicle_decks_enabled(&self) -> bool {
        self.vehicles_enabled() && self.in_wave(gates::VEH_DECKS)
    }

    /// Whether another deck could begin above the highest one.
    pub fn can_raise_deck(&self, id: u32) -> bool {
        self.deck_to_raise(id).is_ok()
    }

    /// An empty deck for the first frame above the highest one.
    pub(in crate::world::vehicles) fn deck_to_raise(&self, id: u32) -> Result<Vehicle> {
        let top = self.decks(id).last().context("unknown vehicle")?;
        ensure!(
            self.in_wave(gates::VEH_DECKS) && top.folded_item.is_none(),
            "a vehicle cannot get decks"
        );
        let level = top.level().checked_add(1).context("too many decks")?;
        let base = self.lowest_deck(id).context("unknown vehicle")?;
        let zone = self.zone_over(&base.zone, level).ok_or_else(|| {
            refusal(
                "이 위로는 갑판을 더 올릴 수 없습니다.",
                "No deck can be added above this one here.",
            )
        })?;
        let mut deck = Vehicle::new(0, "none", "", top.origin, top.facing);
        deck.zone = zone;
        deck.rotation = top.rotation;
        deck.systems.deck = Some(super::Deck {
            base: top.base(),
            level,
            above: None,
            crew_spawned: false,
        });
        Ok(deck)
    }

    /// BN `vehicle::can_mount` between decks: wheels and floats belong on the
    /// lowest one, and a roof with what lies on it excludes a frame above.
    pub(in crate::world::vehicles) fn check_deck_mount(
        &self,
        v: &Vehicle,
        def: &PartDefinition,
        offset: [i16; 2],
    ) -> Result<()> {
        permit!(
            !v.is_upper_deck() || !def.has_flag("WHEEL") && !def.has_flag("FLOATS"),
            "바퀴와 부유 부품은 차량의 맨 아래층에만 설치할 수 있습니다.",
            "Wheels and flotation parts can only be installed on the vehicle's lowest level."
        );
        let data = self.parts_data();
        let deck = |level: Option<u8>| {
            level.and_then(|level| self.decks(v.base()).find(|deck| deck.level() == level))
        };
        let holds = |deck: Option<&Vehicle>, test: fn(&PartDefinition) -> bool| {
            deck.is_some_and(|deck| {
                deck.parts
                    .iter()
                    .any(|p| p.offset == offset && test(data.part_def(p)))
            })
        };
        permit!(
            !holds(deck(v.level().checked_sub(1)), on_top),
            "아래층의 지붕이 막고 있습니다.",
            "The roof of the deck below is in the way."
        );
        permit!(
            !on_top(def) || !holds(deck(v.level().checked_add(1)), |_| true),
            "위층이 막고 있습니다.",
            "The deck above is in the way."
        );
        Ok(())
    }

    /// The highest deck has lost its last frame. Vehicle ids are positions,
    /// so the record stays and stands for nothing.
    pub(in crate::world::vehicles) fn end_deck(&mut self, id: u32) {
        let Some(deck) = self.vehicle(id).and_then(|v| v.systems.deck) else {
            return;
        };
        let ground = self
            .vehicle(deck.base)
            .map(|v| v.zone.clone())
            .expect("the lowest deck");
        let v = self.vehicle_mut(id);
        v.zone = ground;
        v.speed = 0;
        v.systems = Default::default();
        v.folded_item = Some(NO_PACKAGE);
        for part in &mut v.parts {
            part.offset = [0, 0];
        }
        let state = &mut self.fleet.as_mut().expect("has a vehicle").state;
        let below = state
            .vehicles
            .iter_mut()
            .find(|v| v.systems.deck.is_some_and(|d| d.above == Some(id)));
        if let Some(v) = below {
            let flat = v.systems.deck.is_some_and(|d| d.level == 0);
            match &mut v.systems.deck {
                deck if flat => *deck = None,
                Some(deck) => deck.above = None,
                None => {}
            }
        }
        state.join_decks();
    }
}
