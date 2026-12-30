//! The outfit of a new survivor as BN packs it: a drink fills its bottle, a
//! gun lies loaded in its holster, and rounds, knives and cells lie in what
//! holds them. See Item_modifier::modify in item_group.cpp and
//! profession::items in profession.cpp.
use std::collections::BTreeSet;

use anyhow::{ensure, Context, Result};

use super::{CharacterCatalog, CharacterOptions, Profession, StartingItem};
use crate::{
    mapgen::{FoundPiece, GunModifier},
    random::Random,
    Catalog, GunStats, Item,
};

/// Keeps these draws apart from the traits, the age and the start location.
const STREAM: u64 = 0x7061_636b_6564_2121;

impl CharacterCatalog {
    /// The items of a profession in BN order. Each holds its own contents.
    pub(in crate::character) fn packed_items(
        &self,
        data: &Catalog,
        job: &Profession,
        options: &CharacterOptions,
        traits: &BTreeSet<String>,
        seed: u64,
    ) -> Result<Vec<StartingItem>> {
        let rng = &mut Random(seed ^ STREAM);
        let sex = if options.female { "female" } else { "male" };
        let mut pieces = Vec::new();
        for key in ["both", sex] {
            let legacy = job.items.get(&format!("legacy_{key}"));
            for entry in legacy.and_then(|v| v.as_array()).into_iter().flatten() {
                let name = entry.as_str().or_else(|| entry[0].as_str());
                let name = name.context("invalid legacy item")?;
                pieces.push(FoundPiece::new(name).packed(data));
            }
        }
        for key in ["both", sex] {
            if let Some(source) = job.items.get(key) {
                pieces.extend(self.groups.outfit_pieces(data, source, rng)?);
            }
        }
        for (condition, source) in &self.substitutions.bonuses {
            if !condition.matches(traits) {
                continue;
            }
            let bonus = match source["items"][0].as_str() {
                Some(id) => vec![bonus(data, id)?],
                None => self.groups.outfit_pieces(data, source, rng)?,
            };
            pieces.extend(bonus.into_iter().filter(|b| !job.no_bonus.contains(&b.id)));
        }
        let mut issued = Vec::new();
        for piece in pieces {
            self.substitute(data, traits, piece, 0, &mut issued)?;
        }
        let issued = issued
            .into_iter()
            .map(|piece| gear(data, piece, rng))
            .collect::<Result<_>>()?;
        Ok(stacked(data, issued))
    }

    /// An item that a trait replaces leaves its package behind, and an item
    /// inside a package takes the whole package with it.
    fn substitute(
        &self,
        data: &Catalog,
        traits: &BTreeSet<String>,
        piece: FoundPiece,
        depth: u8,
        out: &mut Vec<FoundPiece>,
    ) -> Result<()> {
        ensure!(depth < 32, "outfit substitution cycle at {}", piece.id);
        let new = self.replacement(data, traits, &piece)?;
        if new.is_empty() {
            out.push(piece);
        }
        for piece in new {
            self.substitute(data, traits, piece, depth + 1, out)?;
        }
        Ok(())
    }

    fn replacement(
        &self,
        data: &Catalog,
        traits: &BTreeSet<String>,
        piece: &FoundPiece,
    ) -> Result<Vec<FoundPiece>> {
        let mut new = Vec::new();
        let Some(rules) = self.substitutions.rules.get(&piece.id) else {
            for inner in &piece.inside {
                new.extend(self.replacement(data, traits, inner)?);
            }
            return Ok(new);
        };
        let Some(rule) = rules.iter().find(|r| r.condition.matches(traits)) else {
            return Ok(new);
        };
        let def = data
            .item_definition(&piece.id)
            .with_context(|| format!("unknown starting item {}", piece.id))?;
        let amount = if def.count_by_charges {
            piece.charges.unwrap_or(def.default_charges.into()).max(1)
        } else {
            1
        };
        for (id, ratio) in &rule.items {
            let target = data
                .item_definition(id)
                .with_context(|| format!("unknown replacement {id}"))?;
            let units = (ratio * f64::from(amount)).round().max(1.0);
            ensure!(units <= f64::from(u16::MAX), "substitution amount overflow");
            let units = units as u32;
            if target.count_by_charges {
                let mut next = FoundPiece::new(id);
                next.charges = Some(units);
                new.push(next.packed(data));
            } else {
                new.extend((0..units).map(|_| FoundPiece::new(id).packed(data)));
            }
        }
        Ok(new)
    }
}

/// A thing for a trait has no package, but a tool has its default cell.
fn bonus(data: &Catalog, id: &str) -> Result<FoundPiece> {
    let def = data
        .item_definition(id)
        .with_context(|| format!("unknown bonus item {id}"))?;
    let mut piece = FoundPiece::new(id);
    let cell = def.default_cell.as_deref().map(FoundPiece::new);
    piece.inside.extend(cell);
    Ok(piece)
}

fn gear(data: &Catalog, piece: FoundPiece, rng: &mut Random) -> Result<StartingItem> {
    let kind = data
        .item_kind(&piece.id)
        .with_context(|| format!("unknown starting item {}", piece.id))?;
    let gun = data.gun_stats(kind);
    let mag = data.magazine_stats(kind);
    let mut item = StartingItem {
        id: piece.id,
        count: 1,
        charges: piece.charges,
        flags: piece.flags,
        ..Default::default()
    };
    for rule in &piece.guns {
        load(data, &mut item, kind, rule, rng)?;
    }
    let def = data.definition_for_item(kind).context("missing item")?;
    let cell = def.default_cell.as_deref();
    for rule in &piece.cells {
        let filled = rng.below(100) < u64::from(rule.ammo) && rule.charges == [-1, -1];
        let placed = rng.below(100) < u64::from(rule.magazine);
        if let Some(cell) = cell.filter(|_| item.contents.is_empty() && (filled || placed)) {
            let full = data.item_definition(cell).and_then(|c| c.battery);
            item.contents.push(StartingItem {
                id: cell.to_owned(),
                count: 1,
                charges: full.filter(|_| filled).map(|c| c.capacity),
                ..Default::default()
            });
        }
    }
    // An underbarrel gun comes with the rounds that its entry names.
    let barrel = data.gun_mod_stats(kind).and_then(|m| m.auxiliary.as_ref());
    let rule = piece.cells.iter().rev().find(|r| r.charges != [-1, -1]);
    if let (Some(barrel), Some(rule)) = (barrel, rule) {
        let hi = rule.charges[1].min(barrel.clip_size.into()).max(0);
        let lo = rule.charges[0].clamp(0, hi);
        let rounds = lo + rng.below(u64::from(hi.abs_diff(lo)) + 1) as i32;
        let round = rule.ammo_item.as_ref().filter(|id| {
            let round = data.item_kind(id).and_then(|kind| data.ammo_stats(kind));
            round.map(|round| &round.ammo_type) == barrel.ammo.as_ref()
        });
        if let Some(round) = round.filter(|_| rounds > 0) {
            item.charges = Some(rounds as u32);
            item.ammo = Some(round.clone());
        }
    }
    let mut drink = None;
    for inner in piece.inside {
        let inner = gear(data, inner, rng)?;
        let kind = data.item_kind(&inner.id).context("missing contents")?;
        let def = data.definition_for_item(kind).context("missing contents")?;
        let liquid = def.liquid && def.count_by_charges && inner.container.is_none();
        let round = data.ammo_stats(kind).filter(|_| item.ammo.is_none());
        if round.is_some_and(|round| mag.is_some_and(|mag| mag.accepts_ammo(round))) {
            // What lies in a magazine is its load, also a chemical in a tank.
            let charges = inner.charges.unwrap_or(def.default_charges.into());
            item.charges = Some(charges.max(1));
            item.ammo = Some(inner.id);
        } else if item.magazine.is_none() && gun.is_some_and(|g| g.accepts_magazine(&inner.id)) {
            // A magazine that names a gun as its package is in the gun.
            item.magazine = Some(inner.id);
            item.ammo = inner.ammo;
            item.charges = inner.charges;
        } else if liquid && drink.is_none() {
            drink = Some(inner);
        } else if gun.is_some() && data.gun_mod_stats(kind).is_some_and(|part| part.works()) {
            // A part without a use here, like a shoulder strap, stays inside.
            item.gun_mods.push(inner);
        } else {
            item.contents.push(inner);
        }
    }
    item.contents = stacked(data, item.contents);
    // A record of a liquid names its vessel, which keeps the other contents.
    Ok(match drink {
        Some(drink) => StartingItem {
            container: Some(item.id),
            contents: item.contents,
            flags: item.flags,
            ..drink
        },
        None => item,
    })
}

/// Rounds and magazine by one entry of a group. An entry that names a round
/// without an amount leaves the gun empty, as in BN.
fn load(
    data: &Catalog,
    item: &mut StartingItem,
    kind: Item,
    rule: &GunModifier,
    rng: &mut Random,
) -> Result<()> {
    let gun = data.gun_stats(kind);
    let mag = data.magazine_stats(kind);
    let holder = item.magazine.as_deref().and_then(|id| data.item_kind(id));
    let capacity = holder
        .and_then(|m| data.magazine_stats(m))
        .or(mag)
        .map(|m| m.capacity)
        .or(gun.map(|g| g.clip_size))
        .map_or(0, i32::from);
    let amount = match rule.charges {
        [-1, -1] => None,
        [lo, hi] => {
            let hi = if hi == -1 && capacity > 0 {
                capacity
            } else {
                hi
            };
            let lo = lo.max(0).min(hi);
            Some(lo + rng.below(u64::from(hi.abs_diff(lo)) + 1) as i32)
        }
    }
    .filter(|&n| n != -1);
    let filled = rng.below(100) < u64::from(rule.ammo) && amount.is_none() && item.ammo.is_none();
    let placed = rng.below(100) < u64::from(rule.magazine);
    if placed && item.magazine.is_none() {
        item.magazine = gun.and_then(|g| default_magazine(data, g));
    }
    if !filled && amount.map_or(true, |n| n <= 0) {
        return Ok(());
    }
    let ammo = if let Some(name) = &rule.ammo_item {
        Some(name.clone())
    } else if let Some(group) = &rule.ammo_group {
        let mut budget = usize::from(u16::MAX);
        let rolled = data.item_groups.roll(group, rng, &mut budget)?;
        rolled.into_iter().next().map(|(name, _)| name)
    } else {
        gun.and_then(|g| g.default_ammo.clone())
            .or_else(|| mag.and_then(|m| m.default_ammo.clone()))
    };
    if let Some(ammo) = ammo {
        let amount = amount.map(|n| n.clamp(0, i32::from(u16::MAX)) as u16);
        set_ammo(data, item, kind, ammo, amount)?;
    }
    Ok(())
}

fn default_magazine(data: &Catalog, gun: &GunStats) -> Option<String> {
    let name = gun.default_magazine.as_ref()?;
    let loader = data.item_definition(name)?.flags.contains("SPEEDLOADER");
    (gun.accepts_magazine(name) && !loader).then(|| name.clone())
}

/// BN item::ammo_set. Without an amount the holder is filled, or gets the
/// number of rounds that its default magazine comes with.
fn set_ammo(
    data: &Catalog,
    item: &mut StartingItem,
    kind: Item,
    ammo: String,
    amount: Option<u16>,
) -> Result<()> {
    let round = data
        .item_kind(&ammo)
        .with_context(|| format!("unknown ammo-item {ammo}"))?;
    let gun = data.gun_stats(kind);
    let Some(stats) = data.ammo_for_holder(round, gun) else {
        return Ok(());
    };
    let capacity = if let Some(mag) = data.magazine_stats(kind) {
        mag.accepts_ammo(stats).then_some(mag.capacity)
    } else if let Some(gun) = gun.filter(|g| g.accepts_ammo(stats)) {
        if gun.integral() {
            Some(gun.clip_size)
        } else {
            magazine_for(data, item, gun, &stats.ammo_type, amount)
        }
    } else {
        None
    };
    if let Some(rounds) = capacity.map(|n| amount.unwrap_or(n).min(n)) {
        if rounds > 0 {
            item.charges = Some(rounds.into());
            item.ammo = Some(ammo);
        }
    }
    Ok(())
}

/// Put the default magazine into the gun, or the smallest one that holds the
/// rounds. Return how many of them it takes.
fn magazine_for(
    data: &Catalog,
    item: &mut StartingItem,
    gun: &GunStats,
    caliber: &str,
    amount: Option<u16>,
) -> Option<u16> {
    let stats = |id: &str| data.magazine_stats(data.item_kind(id)?);
    if let Some(mag) = item.magazine.as_deref() {
        return Some(stats(mag)?.capacity);
    }
    let default = default_magazine(data, gun)?;
    let first = stats(&default)?;
    let wanted = amount.unwrap_or(if first.count > 0 {
        first.count
    } else {
        first.capacity
    });
    let (id, capacity) = if first.capacity >= wanted {
        (default, first.capacity)
    } else {
        let mut sizes: Vec<_> = gun
            .magazines
            .get(caliber)?
            .iter()
            .filter_map(|id| Some((stats(id)?.capacity, id)))
            .collect();
        sizes.sort_unstable();
        let fits = sizes.iter().find(|(size, _)| *size >= wanted);
        let &(size, id) = fits.or(sizes.last())?;
        (id.clone(), size)
    };
    item.magazine = Some(id);
    Some(wanted.min(capacity))
}

/// Counted things that lie together are one stack, and equal things in a row
/// are one record with a count.
fn stacked(data: &Catalog, items: Vec<StartingItem>) -> Vec<StartingItem> {
    let mut out: Vec<StartingItem> = Vec::new();
    for item in items {
        let def = data.item_definition(&item.id);
        let units = def.map_or(1, |d| u32::from(d.default_charges.max(1)));
        let plain = item.container.is_none() && item.contents.is_empty();
        let counted = plain && def.is_some_and(|d| d.count_by_charges);
        let own = item.charges.unwrap_or(units);
        let same = |other: &&mut StartingItem| {
            counted
                && StartingItem {
                    charges: item.charges,
                    ..(**other).clone()
                } == item
        };
        if let Some(other) = out.iter_mut().find(same) {
            let sum = other.charges.unwrap_or(units).saturating_add(own);
            other.charges = Some(sum);
            continue;
        }
        match out.last_mut() {
            Some(last)
                if item.gun_mods.is_empty()
                    && StartingItem {
                        count: item.count,
                        ..last.clone()
                    } == item =>
            {
                last.count += item.count;
            }
            _ => out.push(item),
        }
    }
    out
}
