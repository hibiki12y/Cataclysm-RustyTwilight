//! The southern seven-by-four rectangle contains every section used by
//! the Tacoma deliveries. Campaigns from wave 1 on get all nine by nine.
//! Keep the original OMT coordinates on all floors.
use super::{Plan, SiteCatalog};
use anyhow::{ensure, Context, Result};
use std::collections::BTreeMap;

impl SiteCatalog {
    pub(crate) fn ranch_works(&self, whole: bool) -> Result<Self> {
        let source = self
            .plans
            .get("ranch_camp")
            .context("missing Tacoma layout")?;
        let mut floors = BTreeMap::new();
        for z in 0..=3 {
            let full = source.get(&z).context("missing Tacoma level")?;
            ensure!(!full.duplicate, "ambiguous Tacoma level");
            let mut plan = Plan {
                open_air: z == 1,
                ..Plan::default()
            };
            for (&(x, y), part) in &full.cells {
                if whole || ((0..=6).contains(&x) && (5..=8).contains(&y)) {
                    ensure!(part.map.starts_with("ranch_camp_"), "unexpected Tacoma map");
                    plan.cells.insert((x, y), part.clone());
                }
            }
            ensure!(
                plan.cells.len() == [if whole { 81 } else { 28 }, 14, 1, 1][z as usize],
                "incomplete Tacoma layout"
            );
            floors.insert(z, plan);
        }
        Ok(Self {
            plans: BTreeMap::from([("ranch_camp".into(), floors)]),
            ..Self::default()
        })
    }

    pub(crate) fn ranch_elevation(&self, map: &str) -> Option<i8> {
        self.plans
            .get("ranch_camp")?
            .iter()
            .find_map(|(&z, floor)| {
                floor
                    .cells
                    .values()
                    .any(|part| part.map == map)
                    .then_some(z)
            })
    }
}
