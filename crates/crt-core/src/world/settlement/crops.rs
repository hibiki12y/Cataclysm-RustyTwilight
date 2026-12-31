//! Track the planted seed rather than aging an entire inventory pack on
//! the plot. BN divides growth into three epochs scaled to season length.

use super::{index, point, Site, World, SECOND};
use crate::catalog::{Definition, Seed};
use crate::world::gates;
use crate::Point;
use crate::{Calendar, Catalog, Cell, Item, Map, MOVES_PER_TURN};
use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd, Serialize, Deserialize)]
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

    /// The stage that BN's GROWTH_ flag gives to plant furniture. None
    /// without exactly one of these flags.
    pub(in crate::world) fn of(furniture: &Definition) -> Option<Self> {
        let mut stages = [
            (Self::Seed, "GROWTH_SEED"),
            (Self::Seedling, "GROWTH_SEEDLING"),
            (Self::Mature, "GROWTH_MATURE"),
            (Self::Harvest, "GROWTH_HARVEST"),
        ]
        .into_iter()
        .filter(|(_, flag)| furniture.flags.contains(*flag));
        let (stage, _) = stages.next()?;
        stages.next().is_none().then_some(stage)
    }

    fn after(self) -> Option<Self> {
        match self {
            Self::Seed => Some(Self::Seedling),
            Self::Seedling => Some(Self::Mature),
            Self::Mature => Some(Self::Harvest),
            Self::Harvest => None,
        }
    }

    fn of_epochs(epochs: u8) -> Self {
        match epochs {
            0 => Self::Seed,
            1 => Self::Seedling,
            2 => Self::Mature,
            _ => Self::Harvest,
        }
    }

    /// Where BN's growth steps end at an age of `epochs`. A plant never goes
    /// back, and a mature one between one and two epochs still takes a step.
    pub(in crate::world) fn settled(self, epochs: u8) -> Self {
        if self == Self::Mature && epochs == 1 {
            Self::Harvest
        } else {
            self.max(Self::of_epochs(epochs))
        }
    }
}

/// Seconds of one growth step. GROWTH_SCALING is a percentage, or 0 to
/// follow the length of a season.
pub(in crate::world) fn epoch(seed: &Seed, calendar: Calendar, scaling: u64) -> u64 {
    if scaling > 0 {
        return (seed.grow_seconds.saturating_mul(scaling) / 300).max(1);
    }
    (seed
        .grow_seconds
        .saturating_mul(u64::from(calendar.season_days()))
        / 14
        / 3)
    .max(1)
}

/// Whole epochs of an age, from 0 to 3. 0 for a negative age.
pub(in crate::world) fn epochs(epoch: u64, age: i64) -> u8 {
    (u64::try_from(age).unwrap_or(0) / epoch).min(3) as u8
}

/// The stage of a plant that stood at `start` with a seed of `age` seconds
/// and has grown for `grown` seconds since. None if the clock overflows.
fn stage_at(start: CropStage, age: i64, grown: u64, epoch: u64) -> Option<CropStage> {
    let first = epochs(epoch, age);
    let now = epochs(epoch, age.checked_add_unsigned(grown)?);
    Some(if start == CropStage::Mature && first == 0 && now >= 1 {
        CropStage::Harvest
    } else {
        start.max(CropStage::of_epochs(now))
    })
}

/// Whether CRT can take every growth step that this plant still has to take.
pub(in crate::world) fn growable(data: &Catalog, furniture: &Definition) -> bool {
    let mut here = furniture;
    let Some(mut stage) = CropStage::of(here) else {
        return false;
    };
    loop {
        let plant = here.site.plant.as_ref().filter(|p| !p.scaled);
        let (true, Some(plant)) = (here.flags.contains("PLANT"), plant) else {
            return false;
        };
        let next = plant.next.as_deref().map(|id| data.furniture(id));
        let Some(following) = stage.after() else {
            // The harvest must not leave a plant that has no seed.
            return match next {
                Some(next) => next.is_some_and(|f| !f.flags.contains("PLANT")),
                None => true,
            };
        };
        match next.flatten() {
            Some(next) if CropStage::of(next) == Some(following) => {
                here = next;
                stage = following;
            }
            _ => return false,
        }
    }
}

/// What a harvest inherits from its seed.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Taint {
    #[serde(skip_serializing_if = "is_zero")]
    pub poison: i32,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub hidden_poison: bool,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub hidden_hallu: bool,
}

fn is_zero(n: &i32) -> bool {
    *n == 0
}

impl Taint {
    pub(in crate::world) fn is_none(&self) -> bool {
        *self == Self::default()
    }
}

/// What the seed had behind it when BN saved it.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Before {
    /// In seconds. Negative for a birthday that is still to come.
    pub age: i64,
    /// The plant can be ahead of its seed, and it never goes back.
    pub stage: CropStage,
    #[serde(default, skip_serializing_if = "Taint::is_none")]
    pub taint: Taint,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Crop {
    pub seed: String,
    pub planted_at: u64,
    pub stage: CropStage,
    /// Only a crop of a BN import has this.
    #[serde(
        default,
        deserialize_with = "crate::present",
        skip_serializing_if = "Option::is_none"
    )]
    pub before: Option<Before>,
    /// The taint of a seed that was sown in this game.
    #[serde(default, skip_serializing_if = "Taint::is_none")]
    pub taint: Taint,
    #[serde(
        default,
        deserialize_with = "crate::present",
        skip_serializing_if = "Option::is_none"
    )]
    pub fertilizer: Option<Fertilizer>,
}

/// A plant gets fertilizer once in its life.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Fertilizer {
    /// Its token lay on the plant in a BN save. The seed already has the age.
    Imported,
    /// Given in play: the seed is six tenths of a growth step older.
    Given,
}

impl Crop {
    pub(super) fn expected(
        &self,
        map: &Map<'_>,
        calendar: Calendar,
        now: u64,
    ) -> Option<CropStage> {
        let data = map.catalog();
        // Only an imported crop can have a seed that is not food.
        let seed = match self.before {
            Some(_) => data.planted_seed(&self.seed)?.1,
            None => data.item_definition(&self.seed)?.seed.as_ref()?,
        };
        let grown = now.checked_sub(self.planted_at)? / SECOND;
        let (start, age) = self
            .before
            .map_or((CropStage::Seed, 0), |b| (b.stage, b.age));
        let scaling = data.options().asked_int("GROWTH_SCALING", false);
        let step = epoch(seed, calendar, scaling.unwrap_or(0) as u64);
        // BN moves the birthday of the seed back by `get_plant_epoch() * 0.6`.
        let boost = match self.fertilizer {
            Some(Fertilizer::Given) => step.saturating_mul(6) / 10,
            _ => 0,
        };
        stage_at(start, age, grown.saturating_add(boost), step)
    }

    /// The furniture of `stage` for a plant that stands as `now`: BN's own
    /// chain for an imported plant, or `f_plant_*`.
    pub(super) fn furniture<'a>(
        &self,
        data: &'a Catalog,
        now: &'a Definition,
        stage: CropStage,
    ) -> Option<&'a Definition> {
        if self.before.is_none() {
            return data.furniture(stage.furniture());
        }
        let mut here = now;
        // A growable chain has at most three steps.
        for _ in 0..3 {
            if CropStage::of(here)? >= stage {
                break;
            }
            here = data.furniture(here.site.plant.as_ref()?.next.as_deref()?)?;
        }
        (CropStage::of(here) == Some(stage)).then_some(here)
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
            let data = map.catalog();
            let crop = self.crops.get_mut(&i).expect("crop");
            cell.furniture = cell.furniture.and_then(|f| crop.furniture(data, f, stage));
            crop.stage = stage;
            self.set_tile(map, p, cell);
        }
        !changes.is_empty()
    }
}

impl Site {
    /// Drop the crop of a square that breaks. BN keeps the seed under a plant
    /// that is left standing, as on a floor that falls. A sown crop goes as
    /// it always did.
    pub(super) fn break_crop(&mut self, i: u32, stands: bool) {
        if !(stands && self.crops.get(&i).is_some_and(|c| c.before.is_some())) {
            self.crops.remove(&i);
        }
    }
}

impl<'a> World<'a> {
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
        if self.hp > 0 && self.work_site_clear(p) {
            self.edit_site(p, cell);
        }
        Ok(())
    }

    /// Till `p` immediately after a job has already paid the move cost.
    /// Returns `Ok(true)` only when the tile actually changed.
    pub(in crate::world) fn till_now(&mut self, p: Point) -> Result<bool> {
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
        if self.hp > 0 && self.work_site_clear(p) {
            self.edit_site(p, cell);
            return Ok(true);
        }
        Ok(false)
    }

    /// Sow `id` at `p` immediately after a job has already paid the move cost.
    /// Returns `Ok(true)` only when the seed was actually planted.
    pub(in crate::world) fn sow_now(&mut self, p: Point, id: u64) -> Result<bool> {
        let cell = self.work_square(p)?;
        let item = self
            .instance(id)
            .filter(|it| self.in_bag_or_hand(it))
            .context("expected a carried seed")?;
        if self.hp == 0 || !self.work_site_clear(p) {
            return Ok(false);
        }
        self.plant_seed(p, cell, id, item.kind)?;
        self.spend_portion(id);
        Ok(true)
    }

    /// The same as [`World::sow_now`] with a seed that a resident carries.
    pub(in crate::world) fn sow_from_gear(&mut self, npc: u32, p: Point, id: u64) -> Result<bool> {
        let cell = self.map.at(p).context("outside the map")?;
        let item = self.cargo_item(id).context("expected a carried seed")?;
        if !self.work_site_clear(p) {
            return Ok(false);
        }
        self.plant_seed(p, cell, id, item.kind)?;
        let count = self.pack_charges_for(item).unwrap_or(1);
        if count > 1 {
            self.set_cargo_charges(id, count - 1);
        } else if !self.consume_cargo_portion(id) {
            self.drop_spent_gear(npc, id);
        }
        Ok(true)
    }

    fn plant_seed(&mut self, p: Point, mut cell: Cell<'a>, id: u64, kind: Item) -> Result<()> {
        ensure!(
            self.weather().map_or(true, |w| w.temperature_c >= 10.),
            "too cold to plant"
        );
        let data = self.map.catalog();
        let def = data.definition_for_item(kind).context("unknown seed")?;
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
        let taint = self.seed_taint(id, kind);
        let i = index(&self.map, p);
        let crop = Crop {
            seed: def.id.clone(),
            planted_at: self.elapsed_moves,
            stage: CropStage::Seed,
            before: None,
            taint,
            fertilizer: None,
        };
        self.site_mut().crops.insert(i, crop);
        self.edit_site(p, cell);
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
            .filter(|it| self.in_bag_or_hand(it))
            .context("expected a carried seed")?;
        let def = data
            .definition_for_item(item.kind)
            .context("unknown seed")?;
        let seed = def.seed.as_ref().context("item is not a seed")?;
        let kind = item.kind;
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
        if self.hp > 0 && self.work_site_clear(p) {
            let taint = self.seed_taint(id, kind);
            self.spend_portion(id);
            let i = index(&self.map, p);
            let crop = Crop {
                seed: def.id.clone(),
                planted_at: self.elapsed_moves,
                stage: CropStage::Seed,
                before: None,
                taint,
                fertilizer: None,
            };
            self.site_mut().crops.insert(i, crop);
            self.edit_site(p, cell);
        }
        Ok(())
    }

    /// Make a growing crop older, once in its life. It takes the growth steps
    /// of its new age at once, so that the saved stage stays the expected one.
    pub(in crate::world) fn fertilize_crop(&mut self, p: Point) -> Result<()> {
        let i = index(&self.map, p);
        let now = self.elapsed_moves;
        let zone = self.zones.active.as_deref().unwrap_or("valley");
        let settlement = self.settlement.as_mut().context("no settlement")?;
        let site = settlement.zones.get_mut(zone).context("unvisited floor")?;
        let crop = site.crops.get_mut(&i).context("no crop")?;
        ensure!(crop.fertilizer.is_none(), "already fertilized");
        ensure!(crop.stage != CropStage::Harvest, "crop is ready");
        crop.fertilizer = Some(Fertilizer::Given);
        if site.grow(&mut self.map, settlement.calendar, now) {
            self.refresh_senses();
        }
        Ok(())
    }

    /// Return physical ids of the fruit, seed and byproducts. Preparation
    /// on a copy makes a missing harvest definition or failed placement free.
    pub fn harvest(&mut self, p: Point, survival: u8) -> Result<Vec<u64>> {
        self.work_square(p)?;
        let mut next = self.clone();
        let out = next.reap(p, survival)?;
        next.work(10 * MOVES_PER_TURN)?;
        *self = next;
        Ok(out)
    }

    /// The harvest of the crop at `p`, without reach or time.
    pub(in crate::world) fn reap(&mut self, p: Point, survival: u8) -> Result<Vec<u64>> {
        let mut cell = self.map.at(p).context("outside the map")?;
        let crop = self
            .crop_at(p)
            .filter(|c| c.stage == CropStage::Harvest)
            .context("crop not ready")?;
        let data = self.map.catalog();
        let seed = match crop.before {
            Some(_) => data.planted_seed(&crop.seed).map(|(_, seed)| seed),
            None => data
                .item_definition(&crop.seed)
                .and_then(|d| d.seed.as_ref()),
        }
        .context("unknown seed")?;
        // Released campaigns harvest such a plant like any other.
        ensure!(
            seed.fruit != "null" || !self.in_wave(gates::B_PLANTED_CROPS),
            "this plant has no ordinary harvest"
        );
        // An imported planter or rack stays behind after the harvest.
        let left = match crop.before {
            Some(_) => cell
                .furniture
                .and_then(|f| f.site.plant.as_ref()?.next.as_deref())
                .map(|id| data.furniture(id).context("missing harvested furniture"))
                .transpose()?,
            None => None,
        };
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
        let from = crop.before.map_or(crop.taint, |before| before.taint);
        // BN passes it to the fruit and the seeds, not to byproducts.
        let heirs: Vec<_> = out
            .iter()
            .copied()
            .filter(|&id| {
                next.instance(id).is_some_and(|it| {
                    let name = next.item_id(it.kind);
                    name == seed.fruit || name == crop.seed
                })
            })
            .collect();
        next.inherit_harvest(seed, from, &heirs)?;
        let i = index(&self.map, p);
        next.site_mut().crops.remove(&i);
        cell.furniture = left;
        next.edit_site(p, cell);
        *self = next;
        Ok(out)
    }

    /// Remove a planted crop and return its furniture to `plant_data.base`.
    /// Leaves the crop record gone even when no base furniture remains.
    pub(in crate::world) fn clear_crop(&mut self, p: Point) -> bool {
        let Some(mut cell) = self.map.at(p) else {
            return false;
        };
        let Some(furn) = cell.furniture.filter(|f| f.flags.contains("PLANT")) else {
            return false;
        };
        let base = furn
            .site
            .plant
            .as_ref()
            .and_then(|pl| pl.base.as_deref())
            .and_then(|id| self.map.catalog().furniture(id));
        let i = index(&self.map, p);
        let zone = self.zones.active.as_deref().unwrap_or("valley");
        if let Some(site) = self.settlement.as_mut().and_then(|s| s.zones.get_mut(zone)) {
            site.crops.remove(&i);
        }
        cell.furniture = base;
        self.edit_site(p, cell);
        true
    }

    /// Record a freshly sown crop at `p` without spending survivor moves.
    /// Shared by vehicle planters so crops grow by the same rules as hand-sown ones.
    pub(in crate::world) fn sow_crop_at(&mut self, p: Point, seed: String, taint: Taint) {
        let i = index(&self.map, p);
        let crop = Crop {
            seed,
            planted_at: self.elapsed_moves,
            stage: CropStage::Seed,
            before: None,
            taint,
            fertilizer: None,
        };
        self.site_mut().crops.insert(i, crop);
    }

    /// Remove and return the crop record at `p`, if any.
    pub(in crate::world) fn take_crop_at(&mut self, p: Point) -> Option<Crop> {
        let i = index(&self.map, p);
        self.site_mut().crops.remove(&i)
    }

    /// Give a square of an imported floor the record of its BN plant. The
    /// map already has the furniture of that moment.
    pub(in crate::world) fn plant_bn_crop(&mut self, plant: BnPlant<'_>) -> Result<()> {
        let BnPlant {
            zone,
            at,
            seed,
            age,
            taint,
            fertilized,
        } = plant;
        let fertilizer =
            (fertilized && self.in_wave(gates::W_FORAGE)).then_some(Fertilizer::Imported);
        let (map, site) = self.floor_parts(zone)?;
        let stage = map
            .at(at)
            .and_then(|c| c.furniture)
            .and_then(CropStage::of)
            .context("missing BN plant")?;
        let crop = Crop {
            seed: seed.to_owned(),
            planted_at: 0,
            stage,
            before: Some(Before { age, stage, taint }),
            taint: Taint::default(),
            fertilizer,
        };
        site.crops.insert(index(map, at), crop);
        Ok(())
    }
}

/// A plant of a BN import, ready for its floor.
pub(in crate::world) struct BnPlant<'s> {
    pub zone: &'s str,
    pub at: Point,
    pub seed: &'s str,
    /// In seconds at the moment of the import.
    pub age: i64,
    pub taint: Taint,
    /// The fertilizer token of BN lay on the plant.
    pub fertilized: bool,
}

#[cfg(test)]
mod tests {
    use super::*;

    /// GROWTH_SCALING replaces the length of a season, as in BN's
    /// `get_plant_epoch`. Compare a step of a seed of 42 days without it, with
    /// it under two season lengths, and at a scale that leaves no time.
    #[test]
    fn a_scale_replaces_the_season_length() {
        const DAY: u64 = 24 * 3600;
        let seed = Seed {
            fruit: "f".into(),
            grow_seconds: 42 * DAY,
            required_flag: String::new(),
            byproducts: vec![],
            spawn_seeds: true,
            fruit_div: 1,
            inherit_flags: vec![],
            inherit_poison: false,
        };
        let year = |days| Calendar::new(15, 8, days).unwrap();
        assert_eq!(epoch(&seed, year(28), 0), 28 * DAY);
        for days in [14, 28] {
            assert_eq!(epoch(&seed, year(days), 50), 7 * DAY);
        }
        let quick = Seed {
            grow_seconds: 3,
            ..seed
        };
        assert_eq!(epoch(&quick, year(14), 1), 1);
    }

    /// What: the closed formula for imported plants equals BN's growth steps.
    /// Why: import and growth use the formula instead of single steps.
    /// How: run BN's table of grow_plant until nothing changes for each stage
    /// and age, then compare.
    #[test]
    fn settled_equals_repeated_bn_steps() {
        use CropStage::*;
        const E: i64 = 100;
        let step = |stage: CropStage, age: i64| -> CropStage {
            let waits = age < E
                || stage == Harvest
                || (age < 2 * E && stage == Seedling)
                || ((2 * E..3 * E).contains(&age) && stage == Mature);
            if waits {
                stage
            } else {
                stage.after().unwrap()
            }
        };
        let repeat = |mut stage: CropStage, age: i64| {
            for _ in 0..4 {
                stage = step(stage, age);
            }
            stage
        };
        for stage in [Seed, Seedling, Mature, Harvest] {
            for age in [-E, 0, E - 1, E, 2 * E - 1, 2 * E, 3 * E - 1, 3 * E, 9 * E] {
                assert_eq!(
                    stage.settled(epochs(E as u64, age)),
                    repeat(stage, age),
                    "{stage:?} at {age}"
                );
            }
            // Growth after the import is the same as a BN square that is
            // visited every turn.
            for age in (-E..4 * E).step_by(10) {
                let mut here = repeat(stage, age);
                let start = here;
                for grown in 0..=5 * E {
                    here = repeat(here, age + grown);
                    assert_eq!(
                        stage_at(start, age, grown as u64, E as u64),
                        Some(here),
                        "{stage:?} from {age} after {grown}"
                    );
                }
            }
        }
    }

    /// What: only a chain with every remaining stage in order can grow.
    /// Why: a mod can skip a stage, loop, leave the chain or set a multiplier,
    /// and growth would then have no furniture to use.
    /// How: load such furniture from a small catalog and ask for each. The
    /// catalog also has a mod's seed that only changes a part of its parent's
    /// slot, which must load.
    #[test]
    fn growable_needs_every_following_stage() {
        let row = |id: &str, flag: &str, plant: serde_json::Value| {
            serde_json::json!({"type":"furniture","id":id,"name":id,"symbol":"#",
                "move_cost_mod":0,"flags":["PLANT", flag],"plant_data":plant})
        };
        let to = |id: &str| serde_json::json!({ "transform": id });
        let rows = serde_json::json!([
            row("f_ripe", "GROWTH_HARVEST", to("f_null")),
            row("f_mature", "GROWTH_MATURE", to("f_ripe")),
            row("f_good", "GROWTH_SEEDLING", to("f_mature")),
            row("f_skips", "GROWTH_SEED", to("f_mature")),
            row("f_loops", "GROWTH_SEED", to("f_loops")),
            row("f_lost", "GROWTH_MATURE", to("f_nowhere")),
            row("f_fast", "GROWTH_MATURE",
                serde_json::json!({"transform":"f_ripe","growth_multiplier":2.0})),
            row("f_two", "GROWTH_SEED", to("f_good")),
            {"type":"furniture","id":"f_both","name":"both","symbol":"#","move_cost_mod":0,
             "flags":["PLANT","GROWTH_SEED","GROWTH_SEEDLING"],"plant_data":to("f_mature")},
            row("f_again", "GROWTH_HARVEST", to("f_again")),
            row("f_bush", "GROWTH_HARVEST", to("f_good")),
            {"type":"GENERIC","id":"part_seed","name":"part seed","symbol":",",
             "weight":"1 g","volume":"1 ml",
             "seed_data":{"plant_name":"x","fruit":"part_seed","grow":"1 day"}},
            {"type":"GENERIC","id":"part_child","copy-from":"part_seed","name":"child",
             "seed_data":{"harvest_inherit_flags":["HIDDEN_ITEM"]}},
            {"type":"GENERIC","id":"slow_child","copy-from":"part_seed","name":"slow",
             "seed_data":{"grow":"3 days"}},
            {"type":"GENERIC","id":"other_child","copy-from":"slow_child","name":"other",
             "seed_data":{"fruit":"part_child","fruit_div":2}},
        ]);
        let folder = std::env::temp_dir().join(format!("crt-crops-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join("furniture.json"), rows.to_string()).unwrap();
        let data = Catalog::load(&folder);
        std::fs::remove_dir_all(&folder).unwrap();
        let data = data.unwrap();
        let slot = |id| {
            let seed = data.planted_seed(id).unwrap().1;
            (seed.fruit.as_str(), seed.grow_seconds, seed.fruit_div)
        };
        // BN assigns each member of a child on the inherited slot.
        assert_eq!(slot("part_child"), ("part_seed", 86_400, 1));
        assert_eq!(slot("slow_child"), ("part_seed", 3 * 86_400, 1));
        assert_eq!(slot("other_child"), ("part_child", 3 * 86_400, 2));
        let grows = |id| growable(&data, data.furniture(id).unwrap());
        for id in ["f_ripe", "f_mature", "f_good", "f_two"] {
            assert!(grows(id), "{id}");
        }
        for id in [
            "f_skips", "f_loops", "f_lost", "f_fast", "f_both", "f_again", "f_bush",
        ] {
            assert!(!grows(id), "{id}");
        }
    }

    /// What: the rules of a campaign with planted crops bind the growth
    /// chains and the seeds outside food.
    /// Why: a changed chain would move saved plants to other furniture.
    /// How: change each in a small catalog and compare the hashes.
    #[test]
    fn plant_rules_have_their_own_hash() {
        let hashes = |next: &str, days: &str| {
            let rows = serde_json::json!([
                {"type":"furniture","id":"f_young","name":"young","symbol":"#",
                 "move_cost_mod":0,"flags":["PLANT","GROWTH_MATURE"],
                 "plant_data":{"transform":next}},
                {"type":"GENERIC","id":"spore","name":"spore","symbol":",",
                 "weight":"1 g","volume":"1 ml",
                 "seed_data":{"plant_name":"x","fruit":"spore","grow":days}},
            ]);
            let data = Catalog::from_json(&rows.to_string()).unwrap();
            let site = data.site_hash(Calendar::default()).unwrap();
            (site, data.plant_hash(site).unwrap())
        };
        let base = hashes("f_null", "1 day");
        for changed in [hashes("f_other", "1 day"), hashes("f_null", "2 days")] {
            assert_eq!(changed.0, base.0);
            assert_ne!(changed.1, base.1);
        }
    }
}
