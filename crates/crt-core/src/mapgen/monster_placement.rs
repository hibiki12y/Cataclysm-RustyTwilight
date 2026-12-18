//! The plural monsters and place_monsters rules call mapgen_constructor::place_spawns.
//! Unlike a single monster's percentage, chance is a one-in-N gate for a whole population.

use anyhow::{ensure, Context, Result};
use serde::Deserialize;

use super::spawn::{defaulted, Range, SpawnRolls};
use super::weights::Selection;
use crate::{present, random::Random, Catalog, Cell, Map, Point};

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct MonsterPlacement {
    monster: Selection,
    #[serde(default, deserialize_with = "present")]
    x: Option<Range>,
    #[serde(default, deserialize_with = "present")]
    y: Option<Range>,
    #[serde(default, deserialize_with = "defaulted::<_, 1>")]
    chance: Option<Range>,
    #[serde(default, deserialize_with = "defaulted::<_, 1>")]
    repeat: Option<Range>,
    #[serde(default, deserialize_with = "present")]
    density: Option<f32>,
    // BN only uses target to associate a spawn with a running mission.
    #[serde(default, rename = "target")]
    _target: bool,
}

impl MonsterPlacement {
    fn rectangle(&self, width: u16, height: u16) -> Result<Option<(Range, Range)>> {
        let x = self.x.context("missing x coordinate")?;
        let y = self.y.context("missing y coordinate")?;
        // BN's common_check_bounds ignores rules outside every section. Some base maps
        // have an extra row of spawns below the grid, e.g. apartments_con_tower_101.
        if x.bounds().0 >= width || y.bounds().0 >= height {
            return Ok(None);
        }
        x.check_axis("x", width)?;
        y.check_axis("y", height)?;
        Ok(Some((x, y)))
    }

    pub(super) fn validate(&self, size: Option<(u16, u16)>, catalog: &Catalog) -> Result<()> {
        if let Some((width, height)) = size {
            if self.rectangle(width, height)?.is_none() {
                return Ok(());
            }
        } else {
            ensure!(
                self.x.is_none() && self.y.is_none(),
                "coordinates in a symbol rule"
            );
        }
        for id in self.monster.values() {
            ensure!(
                id == "GROUP_NULL" || catalog.groups.contains(id),
                "unknown monster group {id}"
            );
        }
        if let Some(density) = self.density {
            ensure!(
                density == -1.0
                    || (density >= 0.0 && f64::from(density) * 50.0 <= f64::from(i32::MAX)),
                "invalid monster density {density}"
            );
        }
        Ok(())
    }

    pub(super) fn roll(
        &self,
        at: Option<Point>,
        map: &Map,
        rng: &mut Random,
        out: &mut SpawnRolls,
    ) -> Result<()> {
        let (x, y, repeat) = if let Some(point) = at {
            // A symbol only has a piece, whose repeat defaults to one.
            (Range::Fixed(point.x), Range::Fixed(point.y), 1)
        } else {
            let Some((x, y)) = self.rectangle(map.width(), map.height())? else {
                return Ok(());
            };
            let repeat = self.repeat.unwrap_or(Range::Fixed(1)).pick(rng);
            (x, y, repeat.max(1))
        };
        // Standalone CRT maps have no neighboring overmap density. Use 1.0 when the
        // rule delegates to the overmap, with both world spawn multipliers also at 1.0.
        let density = self.density.filter(|&d| d != -1.0).unwrap_or(1.0);
        if density == 0.0 {
            return Ok(());
        }
        out.reserve(repeat)?;
        for _ in 0..repeat {
            let id = self.monster.pick(rng);
            if id == "GROUP_NULL" {
                continue;
            }
            let chance = self.chance.unwrap_or(Range::Fixed(1)).pick(rng);
            if chance > 1 && rng.below(u64::from(chance)) != 0 {
                continue;
            }
            let mut budget = population(density, rng);
            while budget > 0 {
                let position = spawn_point(x, y, map, rng);
                let cost = map.catalog().groups.draw_pack(id, position, rng, out)?;
                budget = budget.saturating_sub(cost);
            }
        }
        Ok(())
    }
}

/// Match the floating point density multiplier and roll_remainder in BN.
fn population(density: f32, rng: &mut Random) -> u64 {
    let mut unit = || (rng.next() >> 11) as f64 / (1_u64 << 53) as f64;
    let amount = f64::from(density) * (10.0 + 40.0 * unit());
    let fraction = amount.fract();
    amount as u64 + u64::from(fraction > 0.0 && unit() <= fraction)
}

/// BN accepts the tenth coordinate even when the whole rectangle is impassable.
fn spawn_point(x: Range, y: Range, map: &Map, rng: &mut Random) -> Point {
    let mut tries = 10;
    loop {
        let pos = Point {
            x: x.pick(rng),
            y: y.pick(rng),
        };
        tries -= 1;
        if tries == 0 || map.at(pos).and_then(Cell::move_cost).is_some() {
            return pos;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{MapSpec, Spawn, SpawnKind};
    use serde_json::{json, Value};

    const POS: Point = Point { x: 1, y: 0 };

    fn catalog() -> Catalog {
        Catalog::from_json(
            r#"[
            {"type":"terrain","id":"floor","name":"floor","move_cost":2,"symbol":"."},
            {"type":"terrain","id":"wall","name":"wall","move_cost":0,"symbol":"X"},
            {"type":"MONSTER","id":"mon_a"},
            {"type":"monstergroup","name":"pack","monsters":[
                {"monster":"mon_a","freq":1000,"cost_multiplier":2,"pack_size":[3,3]}
            ]},
            {"type":"monstergroup","name":"rare","monsters":[
                {"monster":"mon_a","freq":1000,"cost_multiplier":100}
            ]}
        ]"#,
        )
        .unwrap()
    }

    fn test_map(data: &Catalog) -> Map<'_> {
        let spec: MapSpec = serde_json::from_value(json!({
            "rows":[".X","XX"],"terrain":{".":"floor","X":"wall"}
        }))
        .unwrap();
        spec.build(data).unwrap()
    }

    fn sample(rule: Value, at: Option<Point>, seed: u64) -> Result<Vec<Spawn>> {
        let data = catalog();
        let map = test_map(&data);
        let rule: MonsterPlacement = serde_json::from_value(rule)?;
        rule.validate(at.is_none().then_some((map.width(), map.height())), &data)?;
        let mut rolls = SpawnRolls::default();
        rule.roll(at, &map, &mut Random(seed), &mut rolls)?;
        Ok(rolls.spawns)
    }

    /// The fixed seed gives a budget of 45, so eight packs costing six each must be placed.
    /// Overspending does not truncate the last pack or split it into separate markers.
    #[test]
    fn density_is_a_population_budget() {
        for density in [1.0, -1.0] {
            let packs = sample(json!({"monster":"pack","density":density}), Some(POS), 0).unwrap();
            assert_eq!(packs.len(), 8);
            assert!(packs.iter().all(|s| s.kind == SpawnKind::Monster
                && s.id == "mon_a"
                && s.position == POS
                && s.count == 3));
        }
        // The first two densities round in opposite directions, including a sub-unit budget.
        assert_eq!(population(0.1, &mut Random(0)), 5);
        assert_eq!(population(0.001, &mut Random(0)), 0);
        assert_eq!(population(1.0, &mut Random(0)), 45);
    }

    /// Chance is one in N per coordinate repeat. Symbols do not acquire the location's repeat.
    #[test]
    fn chance_and_repeat_gate_the_whole_group() {
        let rule = json!({"monster":"rare","chance":4,"repeat":2,"x":1,"y":0});
        // Seed zero starts with 3, then 0. Only the second attempt can draw a pack.
        assert_eq!(sample(rule, None, 0).unwrap().len(), 1);
        for (chance, seed, expected) in [(4, 0, 0), (4, 6, 1), (0, 0, 1), (1, 0, 1)] {
            let symbol = json!({"monster":"rare","repeat":3,"chance":chance});
            assert_eq!(sample(symbol, Some(POS), seed).unwrap().len(), expected);
        }
        for (repeat, expected) in [(0, 1), (3, 3)] {
            let coord = json!({"monster":"rare","repeat":repeat,"x":1,"y":0});
            assert_eq!(sample(coord, None, 0).unwrap().len(), expected);
        }
    }

    /// A rectangle retries blocked locations, but a fully blocked one still produces a spawn
    /// point on the tenth draw. Pin the next RNG value as well as the selected square.
    #[test]
    fn rectangular_placement_retries_up_to_ten_times() {
        let data = catalog();
        let map = test_map(&data);
        let x = Range::Pair([0, 1]);
        for (y, attempts) in [(0, 2), (1, 10)] {
            let mut rng = Random(0);
            let mut expected = rng;
            for _ in 0..attempts {
                expected.next();
            }
            let p = spawn_point(x, Range::Fixed(y), &map, &mut rng);
            assert_eq!(p, Point { x: 0, y });
            assert_eq!(rng.next(), expected.next());
        }
    }

    /// Some stock maps have extra rectangles starting below the last row. Ignore those
    /// without consuming a random ticket, but reject a range crossing a section boundary.
    #[test]
    fn out_of_grid_anchors_are_skipped_only_when_fully_outside() {
        let data = catalog();
        let spec: MapSpec = serde_json::from_value(json!({
            "rows":vec![".".repeat(48);24], "fill_ter":"floor"
        }))
        .unwrap();
        let map = spec.build(&data).unwrap();
        let size = Some((48, 24));
        let mut rng = Random(42);
        let mut out = SpawnRolls::default();
        for y in [json!(24), json!([24, 43])] {
            let rule: MonsterPlacement = serde_json::from_value(json!({
                "monster":"pack","x":[4,23],"y":y,"repeat":[1,2]
            }))
            .unwrap();
            rule.validate(size, &data).unwrap();
            rule.roll(None, &map, &mut rng, &mut out).unwrap();
        }
        assert!(out.spawns.is_empty());
        assert_eq!(rng.next(), Random(42).next());
        for (x, y) in [([23, 24], [0, 23]), ([24, 47], [23, 24])] {
            let rule: MonsterPlacement = serde_json::from_value(json!({
                "monster":"pack","x":x,"y":y
            }))
            .unwrap();
            assert!(rule.validate(size, &data).is_err());
        }
    }

    /// Invalid rates, coordinates and unselected ids are errors. A null group or zero
    /// density is a valid no-op and yields no map marker.
    #[test]
    fn group_validation_precedes_sampling() {
        for value in [
            json!({"monster":"GROUP_NULL"}),
            json!({"monster":"pack","density":0}),
        ] {
            assert!(sample(value, Some(POS), 0).unwrap().is_empty());
        }
        for value in [
            json!({"monster":{"distribution":["pack", "missing"]},"density":0}),
            json!({"monster":"pack","x":1}),
            json!({"monster":"pack","density":-0.1}),
            json!({"monster":"pack","density":1e40}),
            json!({"monster":"pack","density":null}),
            json!({"monster":"pack","chance":null}),
            json!({"monster":"pack","pack_size":2}),
            json!({"monster":"mon_a"}),
        ] {
            assert!(sample(value.clone(), Some(POS), 0).is_err(), "{value}");
        }
        assert!(sample(json!({"monster":"pack","x":0}), None, 0).is_err());
    }
}
