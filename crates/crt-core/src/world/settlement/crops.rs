//! Track the planted seed rather than aging an entire inventory pack on
//! the plot. BN divides growth into three epochs scaled to season length.

use super::{index, point, Site, World, SECOND};
use crate::Point;
use crate::{Calendar, Map, MOVES_PER_TURN};
use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CropStage {
    Seed,
    Seedling,
    Mature,
    Harvest,
}

impl CropStage {
    pub(super) fn furniture(self) -> &'static str {
        match self {
            Self::Seed => "f_plant_seed",
            Self::Seedling => "f_plant_seedling",
            Self::Mature => "f_plant_mature",
            Self::Harvest => "f_plant_harvest",
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Crop {
    pub seed: String,
    pub planted_at: u64,
    pub stage: CropStage,
}

impl Crop {
    pub(super) fn expected(
        &self,
        map: &Map<'_>,
        calendar: Calendar,
        now: u64,
    ) -> Option<CropStage> {
        let seed = map.catalog().item_definition(&self.seed)?.seed.as_ref()?;
        let epoch = (seed
            .grow_seconds
            .saturating_mul(u64::from(calendar.season_days()))
            / 14
            / 3)
        .max(1);
        Some(match now.checked_sub(self.planted_at)? / SECOND / epoch {
            0 => CropStage::Seed,
            1 => CropStage::Seedling,
            2 => CropStage::Mature,
            _ => CropStage::Harvest,
        })
    }
}

impl Site {
    pub(super) fn grow(&mut self, map: &mut Map<'_>, clock: Calendar, now: u64) -> bool {
        let changes: Vec<_> = self
            .crops
            .iter()
            .filter_map(|(&i, c)| {
                if c.stage == CropStage::Harvest {
                    return None;
                }
                let stage = c.expected(map, clock, now)?;
                (stage != c.stage).then_some((i, stage))
            })
            .collect();
        for &(i, stage) in &changes {
            let p = point(map, i);
            let mut cell = map.at(p).expect("crop tile");
            cell.furniture = map.catalog().furniture(stage.furniture());
            self.crops.get_mut(&i).expect("crop").stage = stage;
            self.set_tile(map, p, cell);
        }
        !changes.is_empty()
    }
}

impl World<'_> {
    pub fn crop_at(&self, p: Point) -> Option<&Crop> {
        self.map.at(p)?;
        self.site()?.crops.get(&index(&self.map, p))
    }

    pub fn till(&mut self, p: Point) -> Result<()> {
        let mut cell = self.work_square(p)?;
        ensure!(
            cell.terrain.flags.contains("PLOWABLE")
                && cell.furniture.is_none()
                && self.items_at(p).is_empty(),
            "soil cannot be tilled"
        );
        cell.terrain = self
            .map
            .catalog()
            .terrain("t_dirtmound")
            .context("missing planting mound")?;
        self.work(300 * MOVES_PER_TURN)?;
        if self.hp > 0 && !self.zombies.iter().any(|m| m.position == p) {
            self.edit_site(p, cell);
        }
        Ok(())
    }

    pub fn sow(&mut self, p: Point, id: u64) -> Result<()> {
        ensure!(
            self.weather().map_or(true, |w| w.temperature_c >= 10.),
            "too cold to plant"
        );
        let mut cell = self.work_square(p)?;
        let data = self.map.catalog();
        let item = self
            .instance(id)
            .filter(|it| it.position.is_none() && !it.equipped)
            .context("expected a carried seed")?;
        let def = data
            .definition_for_item(item.kind)
            .context("unknown seed")?;
        let seed = def.seed.as_ref().context("item is not a seed")?;
        ensure!(
            cell.furniture.is_none()
                && self.items_at(p).is_empty()
                && cell.terrain.flags.contains(&seed.required_flag),
            "unsuitable planting area"
        );
        for stage in [
            CropStage::Seed,
            CropStage::Seedling,
            CropStage::Mature,
            CropStage::Harvest,
        ] {
            ensure!(
                data.furniture(stage.furniture()).is_some(),
                "missing growth stage"
            );
        }
        if seed.required_flag == "PLANTABLE" {
            cell.terrain = data.terrain("t_dirt").context("missing dirt")?;
        }
        cell.furniture = data.furniture(CropStage::Seed.furniture());
        self.work(30 * MOVES_PER_TURN)?;
        if self.hp > 0 && !self.zombies.iter().any(|m| m.position == p) {
            self.spend_seed(id);
            let i = index(&self.map, p);
            let crop = Crop {
                seed: def.id.clone(),
                planted_at: self.elapsed_moves,
                stage: CropStage::Seed,
            };
            self.site_mut().crops.insert(i, crop);
            self.edit_site(p, cell);
        }
        Ok(())
    }

    /// Return physical ids of the fruit, seed and byproducts. Preparation
    /// on a copy makes a missing harvest definition or failed placement free.
    pub fn harvest(&mut self, p: Point, survival: u8) -> Result<Vec<u64>> {
        let mut cell = self.work_square(p)?;
        let crop = self
            .crop_at(p)
            .filter(|c| c.stage == CropStage::Harvest)
            .context("crop not ready")?;
        let data = self.map.catalog();
        let seed = data
            .item_definition(&crop.seed)
            .and_then(|d| d.seed.as_ref())
            .context("unknown seed")?;
        let mut next = self.clone();
        let rolls = &mut next.settlement.as_mut().expect("settlement").rolls;
        let mut pick = |n: u8| (n / 2 + rolls.below(u64::from(n - n / 2) + 1) as u8).max(1);
        let fruits = pick(survival).min(12);
        let seeds = pick(fruits / 2);
        let mut out = Vec::new();
        let mut add = |name: &str, count: u8| -> Result<()> {
            let def = data
                .item_definition(name)
                .with_context(|| format!("unknown harvest {name}"))?;
            let amount = if def.count_by_charges {
                (u32::from(count) * u32::from(def.default_charges) / u32::from(seed.fruit_div))
                    .max(1)
            } else {
                u32::from(count)
            };
            next.make_product(name, amount, p, None, &mut out)
        };
        if seed.spawn_seeds {
            add(&crop.seed, seeds)?;
        }
        add(&seed.fruit, fruits)?;
        for name in &seed.byproducts {
            add(name, 1)?;
        }
        let i = index(&self.map, p);
        next.site_mut().crops.remove(&i);
        cell.furniture = None;
        next.edit_site(p, cell);
        next.work(10 * MOVES_PER_TURN)?;
        *self = next;
        Ok(out)
    }
}
