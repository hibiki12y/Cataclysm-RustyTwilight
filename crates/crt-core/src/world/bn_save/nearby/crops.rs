//! BN keeps the seed of a plant as an item under PLANT furniture and grows the
//! plant when a map loads it again. The import takes the seed off the ground,
//! brings the furniture to the stage that BN shows after enough visits, and
//! gives the settlement a crop that grows from there.
use super::{offset, travel, BnSave, Inventory, Nearby, SUB};
use crate::world::gates;
use crate::world::settlement::{epoch, epochs, growable, BnPlant, CropStage, Taint};
use crate::world::World;
use crate::{Catalog, Point};
use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{HashMap, HashSet};

/// The seed that BN keeps on a square with a plant.
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Planted {
    seed: String,
    /// The BN turn of its birthday. BN omits it for a seed as old as the
    /// cataclysm.
    #[serde(
        default,
        deserialize_with = "crate::present",
        skip_serializing_if = "Option::is_none"
    )]
    born: Option<i32>,
    /// BN fertilizes a plant only while nothing but its seed lies here.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    fertilized: bool,
    #[serde(default, skip_serializing_if = "Taint::is_none")]
    taint: Taint,
}

impl Planted {
    pub(super) fn seed(&self) -> &str {
        &self.seed
    }
}

/// Read the seed from the items of a plant square. None without a seed.
fn planted(stack: &[Value], inventory: &mut Inventory<'_>) -> Result<Option<Planted>> {
    let data = inventory.data;
    let mut found = None;
    for item in stack {
        let id = item["typeid"].as_str().context("missing BN item typeid")?;
        data.item_definition(id)
            .with_context(|| format!("unknown BN item {id}"))?;
        if let Some((def, _)) = data.planted_seed(id) {
            found = Some((item, def));
            break;
        }
    }
    let Some((item, def)) = found else {
        return Ok(None);
    };
    let born = item
        .get("bday")
        .map(i32::deserialize)
        .transpose()
        .context("invalid BN birthday")?;
    let poison = item
        .get("poison")
        .map(i32::deserialize)
        .transpose()
        .context("invalid BN seed poison")?
        .unwrap_or(0);
    let tags = item
        .get("item_tags")
        .map(Vec::<String>::deserialize)
        .transpose()?
        .unwrap_or_default();
    let tagged = |name: &str| tags.iter().any(|tag| tag == name);
    let taint = Taint {
        poison,
        hidden_poison: tagged("HIDDEN_POISON"),
        hidden_hallu: tagged("HIDDEN_HALLU"),
    };
    if !taint.is_none() {
        inventory
            .warnings
            .insert("Poison of planted mushrooms does not pass to their harvest.".into());
    }
    // The seed counts as an item, as it did on the ground.
    inventory.remaining = inventory
        .remaining
        .checked_sub(1)
        .context("too many BN items")?;
    // BN removes everything on the square at harvest.
    if stack
        .iter()
        .any(|other| !std::ptr::eq(other, item) && other["typeid"] != "fertilizer")
    {
        inventory
            .warnings
            .insert("Items buried with a planted crop were omitted.".into());
    }
    Ok(Some(Planted {
        seed: def.id.clone(),
        born,
        fertilized: stack.len() > 1,
        taint,
    }))
}

/// Take the seeds of one submap out of its ground items. `items` keeps the
/// other squares.
pub(super) fn take_seeds(
    at: Point,
    furniture: &mut Vec<(u16, u16, String)>,
    items: &mut Vec<Value>,
    inventory: &mut Inventory<'_>,
) -> Result<Vec<(Point, Planted)>> {
    let data = inventory.data;
    let plant = |id: &str| data.furniture(id).is_some_and(|f| growable(data, f));
    if !furniture.iter().any(|(_, _, id)| plant(id)) {
        let plants = furniture
            .iter()
            .filter_map(|(_, _, id)| data.furniture(id))
            .any(|f| f.flags.contains("PLANT"));
        if plants {
            inventory
                .warnings
                .insert("Some plants cannot grow in CRT.".into());
        }
        return Ok(Vec::new());
    }
    // Rows disappear below, so check what the area cannot see afterwards.
    let mut taken = HashSet::new();
    for (x, y, _) in furniture.iter() {
        ensure!(
            taken.insert(offset(at, *x, *y)?),
            "invalid or duplicate BN furniture"
        );
    }
    let mut stacks = HashMap::new();
    for (n, row) in items.chunks_exact(3).enumerate() {
        let pos = offset(
            at,
            serde_json::from_value(row[0].clone())?,
            serde_json::from_value(row[1].clone())?,
        )?;
        ensure!(row[2].is_array(), "invalid BN ground items");
        ensure!(
            stacks.insert(pos, n).is_none(),
            "invalid or duplicate BN stack"
        );
    }
    let mut crops = Vec::new();
    let mut gone = HashSet::new();
    let mut used = HashSet::new();
    let mut kept = Vec::with_capacity(furniture.len());
    for (x, y, id) in furniture.drain(..) {
        let pos = offset(at, x, y)?;
        if !plant(&id) {
            if data
                .furniture(&id)
                .is_some_and(|f| f.flags.contains("PLANT"))
            {
                inventory
                    .warnings
                    .insert("Some plants cannot grow in CRT.".into());
            }
            kept.push((x, y, id));
            continue;
        }
        let row = stacks.get(&pos).copied();
        let stack = row.and_then(|n| items[n * 3 + 2].as_array());
        match planted(stack.map_or(&[], Vec::as_slice), inventory)? {
            Some(crop) => {
                crops.push((pos, crop));
                kept.push((x, y, id));
            }
            // BN removes such a plant with everything on it.
            None => {
                inventory
                    .warnings
                    .insert("Plants without a seed were removed.".into());
                gone.insert(pos);
            }
        }
        used.extend(row);
    }
    *furniture = kept;
    let mut n = 0;
    items.retain(|_| {
        n += 1;
        !used.contains(&((n - 1) / 3))
    });
    Ok(crops)
}

impl Nearby {
    /// For the item limit in `BnSave::validate`.
    pub(in crate::world::bn_save) fn crop_count(&self) -> usize {
        self.extras.as_ref().map_or(0, |extras| extras.crops.len())
    }

    /// The furniture row of a square.
    fn plant_row(&self, at: Point) -> Option<(usize, usize)> {
        let origin = Point {
            x: at.x / SUB * SUB,
            y: at.y / SUB * SUB,
        };
        let chunk = self.chunks.iter().position(|c| c.at == origin)?;
        let row = self.chunks[chunk]
            .furniture
            .iter()
            .position(|(x, y, _)| (origin.x + x, origin.y + y) == (at.x, at.y))?;
        Some((chunk, row))
    }

    fn crops(&self) -> &[(Point, Planted)] {
        self.extras.as_ref().map_or(&[], |extras| &extras.crops)
    }
}

impl BnSave {
    /// Age of a seed in seconds at the moment of the import.
    fn seed_age(&self, crop: &Planted) -> i64 {
        let born = crop.born.map_or(self.cataclysm.unwrap_or(0), i64::from);
        i64::from(self.turn).saturating_sub(born)
    }

    /// How many whole growth steps the age of a seed allows.
    fn crop_epochs(&self, crop: &Planted, data: &Catalog) -> Result<u8> {
        let (_, seed) = data.planted_seed(&crop.seed).context("unknown BN seed")?;
        Ok(epochs(epoch(seed, self.calendar()), self.seed_age(crop)))
    }

    /// Bring every plant to the stage that BN shows after enough visits.
    pub(super) fn settle_crops(&mut self, data: &Catalog) -> Result<()> {
        let mut steps = Vec::new();
        for (area, floor) in self.native_areas().enumerate() {
            for (at, crop) in floor.crops() {
                let (chunk, row) = floor.plant_row(*at).context("missing BN plant")?;
                let mut here = data
                    .furniture(&floor.chunks[chunk].furniture[row].2)
                    .context("missing BN plant")?;
                let stage = CropStage::of(here).context("missing BN plant")?;
                let goal = stage.settled(self.crop_epochs(crop, data)?);
                if goal == stage {
                    continue;
                }
                while CropStage::of(here) != Some(goal) {
                    let next = here.site.plant.as_ref().and_then(|p| p.next.as_deref());
                    here = next
                        .and_then(|id| data.furniture(id))
                        .context("broken BN plant")?;
                }
                steps.push((area, chunk, row, here.id.clone()));
            }
        }
        let mut areas: Vec<_> = self
            .nearby
            .iter_mut()
            .chain(self.floors.iter_mut().flatten())
            .collect();
        for (area, chunk, row, id) in steps {
            areas[area].chunks[chunk].furniture[row].2 = id;
        }
        Ok(())
    }

    /// The checks of crops that need the definitions.
    pub(super) fn validate_crops(&self, data: &Catalog) -> Result<()> {
        // A seed without a birthday takes its age from this copy of BN's
        // calendar start, so it must be the one of the validated clock.
        ensure!(
            self.native_areas().all(|area| area.crops().is_empty())
                || self
                    .native_evolution()
                    .is_some_and(|clock| Some(clock.calendar_start) == self.cataclysm),
            "invalid BN calendar start"
        );
        for area in self.native_areas() {
            let mut planted = HashSet::new();
            for (at, crop) in area.crops() {
                let steps = self.crop_epochs(crop, data)?;
                let stage = area
                    .plant_row(*at)
                    .and_then(|(c, r)| data.furniture(&area.chunks[c].furniture[r].2))
                    .filter(|f| growable(data, f))
                    .and_then(CropStage::of);
                ensure!(
                    stage.is_some_and(|stage| stage.settled(steps) == stage),
                    "invalid BN crop stage"
                );
                planted.insert(*at);
            }
            if !self.in_wave(gates::B_PLANTED_CROPS) {
                continue;
            }
            for chunk in &area.chunks {
                for (x, y, id) in &chunk.furniture {
                    ensure!(
                        !data.furniture(id).is_some_and(|f| growable(data, f))
                            || planted.contains(&offset(chunk.at, *x, *y)?),
                        "BN plant without a seed"
                    );
                }
            }
        }
        Ok(())
    }

    /// Give the settlement of a new game the crops of every floor.
    pub(super) fn plant_crops(&self, world: &mut World<'_>) -> Result<()> {
        if !world.settlement_enabled() {
            return Ok(());
        }
        let start = self.nearby.as_ref().context("no BN world")?.origin;
        for area in self.native_areas() {
            let zone = travel::name(area.origin, start);
            for (at, crop) in area.crops() {
                world.plant_bn_crop(BnPlant {
                    zone: &zone,
                    at: *at,
                    seed: &crop.seed,
                    age: self.seed_age(crop),
                    taint: crop.taint,
                })?;
            }
        }
        Ok(())
    }

    /// How many squares have a crop, for the world report. None without any.
    pub(super) fn crops_info(&self) -> Option<usize> {
        let count = self.native_areas().map(Nearby::crop_count).sum();
        (count > 0).then_some(count)
    }
}
