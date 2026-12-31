//! BN group placements and explicit loot. See jmapgen_item_group, jmapgen_loot and
//! mapgen_constructor::place_items. The preview records base ids and counts before packaging.

use anyhow::{bail, ensure, Context, Result};
use serde::Deserialize;

use super::known::Known;
use super::spawn::{defaulted, Range, SpawnRolls};
use super::{
    firearms::Loot,
    item_state::{placement_seed, FoundState, Layer},
    spawn_rates::{Rate, RateRule},
    FoundFirearm, GunModifier, ItemSource, Spawn, SpawnKind,
};
use crate::{present, random::Random, Catalog, Point};

/// One draw places the whole collection on the same square, including duplicate entries.
pub(super) fn place(
    out: &mut SpawnRolls,
    position: Point,
    items: Vec<Loot>,
    catalog: &Catalog,
    rng: &Random,
    copy: u16,
    rule: RateRule,
) -> Result<()> {
    let seed = rng.0;
    // Everything from one draw shares its rate, whatever it contains.
    let draw = placement_seed(rng, "", position, copy);

    out.reserve(u16::try_from(items.len().saturating_sub(1)).context("too many loot entries")?)?;
    for (n, item) in items.into_iter().enumerate() {
        let Loot {
            id,
            count,
            modifiers,
            layers,
        } = item;
        let firearm = (!modifiers.is_empty()
            && catalog.item_kind(&id).is_some_and(|kind| {
                catalog.gun_stats(kind).is_some() || catalog.magazine_stats(kind).is_some()
            }))
        .then(|| {
            Box::new(FoundFirearm {
                seed: seed ^ (out.spawns.len() as u64).wrapping_mul(0x9e37_79b9_7f4a_7c15),
                modifiers,
            })
        });
        let row = draw ^ (n as u64 + 1).wrapping_mul(0x9e37_79b9_7f4a_7c15);
        let state = FoundState::new(row, layers, Rate::new(draw, rule));
        out.spawns.push(Spawn {
            firearm,
            state: Some(Box::new(state)),
            ..Spawn::new(SpawnKind::Item, id, position, count)
        });
    }
    Ok(())
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct ItemPlacement {
    item: ItemSource,
    #[serde(default, deserialize_with = "present")]
    x: Option<Range>,
    #[serde(default, deserialize_with = "present")]
    y: Option<Range>,
    #[serde(default, alias = "prob", deserialize_with = "defaulted::<_, 1>")]
    chance: Option<Range>,
    #[serde(default, deserialize_with = "defaulted::<_, 1>")]
    repeat: Option<Range>,
    // Some palettes specify additional per-item state, outside an id/count preview.
    #[serde(default)]
    ammo: u8,
    #[serde(default)]
    magazine: u8,
    #[serde(default, rename = "damage", deserialize_with = "present")]
    _damage: Option<Range>,
    /// JSON comment rewritten from `"//"` only for `W_CODEX_MAPGEN_W2_B1` (`#459`).
    #[serde(default, rename = "\0codex_comment")]
    _comment: Option<String>,
}

impl ItemPlacement {
    pub(super) fn validate(&self, size: Option<(u16, u16)>, catalog: Known) -> Result<()> {
        match size {
            Some((w, h)) => {
                self.x.context("missing x coordinate")?.check_axis("x", w)?;
                self.y.context("missing y coordinate")?.check_axis("y", h)?;
            }
            None => ensure!(
                self.x.is_none() && self.y.is_none(),
                "coordinates in a symbol rule"
            ),
        }
        let (lo, hi) = self.chance.unwrap_or(Range::Fixed(1)).bounds();
        ensure!(lo > 0 && hi <= 100, "item group chance must be in 1..=100");
        ensure!(
            self.ammo <= 100 && self.magazine <= 100,
            "invalid ammunition percentage"
        );
        self.item.validate(catalog)
    }

    pub(super) fn roll(
        &self,
        at: Option<Point>,
        catalog: &Catalog,
        rng: &mut Random,
        out: &mut SpawnRolls,
    ) -> Result<()> {
        let repeat = self.repeat.unwrap_or(Range::Fixed(1));
        let location = if at.is_some() { 1 } else { repeat.pick(rng) };
        let attempts = location.max(repeat.pick(rng));
        out.reserve(attempts)?;
        for n in 0..attempts {
            // At the default item rate BN's roll_remainder(chance / 100) yields zero or one.
            let chance = self.chance.unwrap_or(Range::Fixed(1)).pick(rng);
            if chance < 100 && rng.below(100) >= u64::from(chance) {
                continue;
            }
            let position = match at {
                Some(p) => p,
                None => Point {
                    x: self.x.context("missing x coordinate")?.pick(rng),
                    y: self.y.context("missing y coordinate")?.pick(rng),
                },
            };
            let items = self.item.loot(catalog, rng, &mut out.group_budget)?;
            let rule = if self.item.is_item(catalog) {
                RateRule::Named
            } else {
                RateRule::Group
            };
            place(out, position, items, catalog, rng, n, rule)?;
        }
        Ok(())
    }
}

/// Unlike place_items, place_loot explicitly distinguishes an item id from a group id.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct LootPlacement {
    #[serde(default, deserialize_with = "present")]
    item: Option<String>,
    #[serde(default, deserialize_with = "present")]
    group: Option<String>,
    x: Range,
    y: Range,
    #[serde(default, deserialize_with = "present")]
    chance: Option<u16>,
    #[serde(default, deserialize_with = "defaulted::<_, 1>")]
    repeat: Option<Range>,
    #[serde(default)]
    ammo: u8,
    #[serde(default)]
    magazine: u8,
}

impl LootPlacement {
    pub(super) fn below(&self, height: u16) -> bool {
        self.y.bounds().0 >= height
    }

    pub(super) fn validate(&self, (width, height): (u16, u16), catalog: Known) -> Result<()> {
        self.x.check_axis("x", width)?;
        self.y.check_axis("y", height)?;
        ensure!(self.chance.unwrap_or(100) <= 100, "invalid loot chance");
        ensure!(
            self.ammo <= 100 && self.magazine <= 100,
            "invalid ammunition percentage"
        );
        match (&self.item, &self.group) {
            (Some(id), None) => ensure!(catalog.has_item(id), "unknown loot item {id}"),
            (None, Some(id)) => {
                ensure!(catalog.item_groups.contains(id), "unknown loot group {id}")
            }
            _ => bail!("expected exactly one of item or group in place_loot"),
        }
        Ok(())
    }

    pub(super) fn roll(
        &self,
        catalog: &Catalog,
        rng: &mut Random,
        out: &mut SpawnRolls,
    ) -> Result<()> {
        // load_objects<jmapgen_loot> clamps either repeat endpoints or chance at rate 1.0.
        let repeat = self.repeat.unwrap_or(Range::Fixed(1));
        let mut chance = self.chance.unwrap_or(100);
        let mut single = true;
        let repeat = match repeat {
            Range::Fixed(1) | Range::Pair([_, 1]) => {
                chance = chance.max(1);
                repeat
            }
            _ => {
                single = false;
                let (lo, hi) = repeat.bounds();
                Range::Pair([lo.max(1), hi.max(1)])
            }
        };
        let attempts = repeat.pick(rng).max(1);
        out.reserve(attempts)?;
        for n in 0..attempts {
            if chance < 100 && rng.below(100) >= u64::from(chance) {
                continue;
            }
            let mut items = match &self.item {
                Some(id) => vec![Loot {
                    id: id.clone(),
                    count: 1,
                    modifiers: Vec::new(),
                    layers: Vec::new(),
                }],
                None => ItemSource::named_group(self.group.clone().context("missing loot group")?)
                    .loot(catalog, rng, &mut out.group_budget)?,
            };
            // jmapgen_loot wraps its source in a new collection. Unlike
            // jmapgen_item_group it forwards these two percentages.
            if self.ammo != 0 || self.magazine != 0 {
                let rule = GunModifier {
                    ammo: self.ammo,
                    magazine: self.magazine,
                    ..Default::default()
                };
                let layer = Layer::modify(&rule);
                for item in &mut items {
                    item.modifiers.push(rule.clone());
                    item.layers.push(layer.clone());
                }
            } else {
                for item in &mut items {
                    item.layers.push(Layer::Package);
                }
            }
            let position = Point {
                x: self.x.pick(rng),
                y: self.y.pick(rng),
            };
            let rule = RateRule::Loot(single.then_some(chance));
            place(out, position, items, catalog, rng, n, rule)?;
        }
        Ok(())
    }
}

impl Catalog {
    /// Mission updates can paint only supplies over an existing building.
    /// Reuse the regular mapgen validation, draw limits and repeat rules.
    pub(crate) fn mission_stock(
        &self,
        source: &serde_json::Value,
        size: [u16; 2],
        rolls: &mut Random,
    ) -> Result<Vec<Spawn>> {
        #[derive(Deserialize)]
        struct Stock {
            #[serde(default)]
            place_item: Vec<super::SpawnRule>,
            #[serde(default)]
            place_items: Vec<ItemPlacement>,
            #[serde(default)]
            items: std::collections::BTreeMap<char, ItemPlacement>,
        }
        let rules = Stock::deserialize(source)?;
        let mut out = SpawnRolls::default();
        let bounds = Some((size[0], size[1]));
        if !rules.items.is_empty() {
            for rule in rules.items.values() {
                rule.validate(None, self.into())?;
            }
            let rows = source["rows"]
                .as_array()
                .context("missing mission stock rows")?;
            ensure!(rows.len() == usize::from(size[1]), "invalid stock height");
            for (y, line) in rows.iter().enumerate() {
                let line = line.as_str().context("invalid mission stock row")?;
                ensure!(
                    line.chars().count() == usize::from(size[0]),
                    "invalid stock width"
                );
                for (x, glyph) in line.chars().enumerate() {
                    if let Some(rule) = rules.items.get(&glyph) {
                        rule.roll(
                            Some(Point {
                                x: x as u16,
                                y: y as u16,
                            }),
                            self,
                            rolls,
                            &mut out,
                        )?;
                    }
                }
            }
        }
        for rule in rules.place_item {
            rule.validate(SpawnKind::Item, bounds, self.into())?;
            rule.roll(None, self, rolls, &mut out)?;
        }
        for rule in rules.place_items {
            rule.validate(bounds, self.into())?;
            rule.roll(None, self, rolls, &mut out)?;
        }
        out.spawns.retain(|s| self.spawn_enabled(s.kind, &s.id));
        Ok(out.spawns)
    }
}
