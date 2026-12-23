//! What the calendar does to plants: BN `restock_fruits` and `produce_sap`.
//! BN does both when it loads a map again. CRT counts them on the clock, so the
//! result does not depend on how the time is cut.

use crate::{
    world::{gates, World},
    Calendar, Point,
};

const DAY: u64 = 86_400;
/// Charges of sap that one tree gives in a year: BN `maple_sap_per_season * 4`.
const YEARLY_SAP: u64 = 224;

/// Seconds from the start of spring of year 0 to `at` in which maples run: from
/// the last quarter of winter to the middle of spring.
fn sap_seconds(at: u64, season: u64) -> u64 {
    let year = 4 * season;
    let (years, rest) = (at / year, at % year);
    years * (3 * season / 4) + rest.min(season / 2) + rest.saturating_sub(15 * season / 4)
}

/// Charges of sap between two times in seconds.
fn sap_charges(from: u64, to: u64, season_days: u8) -> u64 {
    let season = u64::from(season_days) * DAY;
    let each = (3 * season / 4 / YEARLY_SAP).max(1);
    (sap_seconds(to, season) / each).saturating_sub(sap_seconds(from, season) / each)
}

impl World<'_> {
    /// Let the plants of the active floor live through the time from `start` to
    /// now. True if a tile changed.
    pub(in crate::world) fn tick_flora(&mut self, start: u64) -> bool {
        if !self.in_wave(gates::W_FORAGE) {
            return false;
        }
        let Some(calendar) = self.settlement.as_ref().map(|s| s.calendar) else {
            return false;
        };
        let (from, to) = (
            calendar.seconds(start),
            calendar.seconds(self.elapsed_moves),
        );
        let sap = sap_charges(from, to, calendar.season_days());
        if sap > 0 {
            self.run_sap(sap);
        }
        self.regrow(calendar, from, to)
    }

    fn flora_squares(&self) -> impl Iterator<Item = Point> {
        let (width, height) = (self.map.width(), self.map.height());
        (0..height).flat_map(move |y| (0..width).map(move |x| Point { x, y }))
    }

    /// Each harvested tile takes one step at every season boundary. The longest
    /// chain of BN, a young hive, has two.
    fn regrow(&mut self, calendar: Calendar, from: u64, to: u64) -> bool {
        let season = u64::from(calendar.season_days()) * DAY;
        let steps = (to / season).saturating_sub(from / season).min(4);
        if steps == 0 {
            return false;
        }
        let data = self.map.catalog();
        let mut changed = false;
        for p in self.flora_squares() {
            let Some(mut cell) = self.map.at(p) else {
                continue;
            };
            let mut grew = false;
            for _ in 0..steps {
                let next = Some(cell.terrain)
                    .filter(|t| t.flags.contains("HARVESTED"))
                    .and_then(|t| data.terrain(t.site.transforms_into.as_deref()?));
                if let Some(next) = next {
                    cell.terrain = next;
                    grew = true;
                }
                if let Some(old) = cell.furniture.filter(|f| f.flags.contains("HARVESTED")) {
                    let next = old.site.transforms_into.as_deref();
                    cell.furniture = next.and_then(|id| data.furniture(id));
                    grew = true;
                }
            }
            if grew {
                self.set_site_tile(p, cell);
                changed = true;
            }
        }
        changed
    }

    /// The sap goes into the first vessel on a tapped tree. What does not fit,
    /// and the sap of a tree without a vessel, is lost.
    fn run_sap(&mut self, charges: u64) {
        let Some(sap) = self.map.catalog().item_kind("maple_sap") else {
            return;
        };
        let trees: Vec<_> = self
            .flora_squares()
            .filter(|&p| {
                self.map
                    .at(p)
                    .is_some_and(|c| c.terrain.id == "t_tree_maple_tapped")
            })
            .collect();
        for tree in trees {
            let vessel = self.lying_on(tree).into_iter().find(|item| {
                self.item_definition(item.kind)
                    .and_then(|def| def.container)
                    .is_some_and(|slot| slot.watertight)
            });
            let Some(vessel) = vessel.map(|item| item.id) else {
                continue;
            };
            let room = self.remaining_charges(vessel, sap);
            let amount = u16::try_from(charges).unwrap_or(u16::MAX).min(room);
            if amount == 0 {
                continue;
            }
            let empty = self.contents(vessel).is_none();
            if self.add_liquid(vessel, sap, amount).is_err() {
                continue;
            }
            // BN draws for every fill, but only an empty vessel takes it.
            if empty {
                self.check_funnel_water(vessel);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Cell, Map, Wave, World};

    /// What: a jar on a tapped maple in a campaign of 0.209.0 and of today.
    /// Why: sap belongs to the rule wave of this package, and no public call
    /// puts a jar on the tree of an old game. How: place it directly and wait a
    /// day of early spring.
    #[test]
    fn an_earlier_campaign_gets_no_sap() {
        let data = crate::catalog::checkout::data();
        let filled = |wave| {
            let dirt = Cell {
                terrain: data.terrain("t_dirt").unwrap(),
                furniture: None,
            };
            let maple = Cell {
                terrain: data.terrain("t_tree_maple_tapped").unwrap(),
                furniture: None,
            };
            let map = Map::from_cells(data, 2, 1, vec![dirt, maple]);
            let mut w = World::new(map, Point { x: 0, y: 0 }).unwrap();
            let calendar = Calendar::new(0, 12, 30).unwrap();
            w.enable_wave(wave).unwrap();
            w.enable_senses(calendar).unwrap();
            w.enable_settlement(calendar).unwrap();
            let jar = data.item_kind("jar_3l_glass").unwrap();
            w.place_ground_stack(Point { x: 1, y: 0 }, jar, 1).unwrap();
            w.advance_time(DAY as u32 * 100).unwrap();
            let filled = w.instances().any(|i| w.contents(i.id).is_some());
            filled
        };
        assert!(filled(Wave::CURRENT));
        assert!(!filled(Wave::of_release("0.209.0").unwrap()));
    }

    /// What: the number of charges of sap. Why: BN gives 224 a year, one in
    /// each `int(0.75 * season) / 224` seconds of the running time. How: days
    /// counted by hand for seasons of 30 and 14 days.
    #[test]
    fn sap_runs_in_late_winter_and_early_spring() {
        let at = |days: f64| (days * DAY as f64) as u64;
        let count = |from: f64, to: f64| sap_charges(at(from), at(to), 30);
        assert_eq!(count(0., 1.), 9);
        assert_eq!(count(0., 2.), 19);
        assert_eq!(count(0., 15.), 149);
        assert_eq!(count(15., 112.5), 0);
        assert_eq!(count(15., 113.), 5);
        assert_eq!(count(15., 120.), 75);
        assert_eq!(count(0., 120.), 224);
        assert_eq!(sap_charges(0, DAY, 14), 21);
        // One wait and many short ones give the same.
        let split: u64 = (0..1000)
            .map(|i| sap_charges(i * 86, (i + 1) * 86, 30))
            .sum();
        assert_eq!(split, sap_charges(0, 86_000, 30));
    }
}
