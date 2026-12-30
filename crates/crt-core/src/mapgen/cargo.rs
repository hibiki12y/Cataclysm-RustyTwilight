//! What a new vehicle carries, drawn as map loot is, with BN's own rules for
//! the charges of a new tool and for the spawn rate. See
//! `vehicle::place_spawn_items` in vehicle.cpp.
use anyhow::Result;

use super::{
    item_state::{resolve, FoundPiece, Layer},
    spawn_rates::{category_rate, option, roll_remainder},
};
use crate::{random::Random, Catalog};

impl Catalog {
    /// An explicit id, in its default container.
    pub(crate) fn cargo_item(&self, id: &str, rng: &mut Random) -> Result<FoundPiece> {
        self.cargo_draw(id, &[Layer::Package], rng)
    }

    /// Everything that one roll of the group makes, in BN order, each copy
    /// made anew.
    pub(crate) fn cargo_group(&self, id: &str, rng: &mut Random) -> Result<Vec<FoundPiece>> {
        let mut pieces = Vec::new();
        for row in self.item_groups.loot(id, rng, &mut usize::from(u16::MAX))? {
            for _ in 0..row.count {
                pieces.push(self.cargo_draw(&row.id, &row.layers, rng)?);
            }
        }
        Ok(pieces)
    }

    /// Everything that one roll of a monster's death drops makes, with BN's
    /// modifier state (damage, charges, contents) and global × category spawn
    /// rate filter (preserving `MISSION_ITEM` flags unconditionally).
    pub(crate) fn death_drop_pieces(
        &self,
        monster: &crate::MonsterDefinition,
        rng: &mut Random,
    ) -> Result<Vec<FoundPiece>> {
        let mut pieces = Vec::new();
        for row in self.roll_death_drops_loot(
            monster.death_drops.as_deref(),
            &monster.extra_death_drops,
            rng,
        )? {
            for _ in 0..row.count {
                if !self.spawn_enabled(crate::SpawnKind::Item, &row.id) {
                    continue;
                }
                let piece = self.cargo_draw(&row.id, &row.layers, rng)?;
                let mission = self
                    .item_definition(&piece.id)
                    .is_some_and(|d| d.flags.contains("MISSION_ITEM"));
                if mission || self.keeps_cargo(&piece, rng) {
                    pieces.push(piece);
                }
            }
        }
        Ok(pieces)
    }

    /// Whether BN knows the group of a vehicle's `item_groups`.
    pub(crate) fn has_cargo_group(&self, id: &str) -> bool {
        self.item_groups.contains(id)
    }

    /// BN `item::item`: a tool may draw the charges that it starts with.
    pub(crate) fn new_piece(&self, id: &str, rng: &mut Random) -> FoundPiece {
        let mut piece = FoundPiece::new(id);
        if let Some(list) = self
            .item_definition(id)
            .map(|def| &def.rand_charges)
            .filter(|list| list.len() > 1)
        {
            piece.charges = Some(rand_charges(list, rng));
        }
        piece
    }

    fn cargo_draw(&self, id: &str, layers: &[Layer], rng: &mut Random) -> Result<FoundPiece> {
        let mut piece = resolve(self, self.new_piece(id, rng), layers, rng)?;
        // A magazine as a "container" keeps the default charges of its liquid,
        // as BN does: in_container fills only real containers.
        if layers.first() == Some(&Layer::Package)
            && self
                .item_kind(&piece.id)
                .is_some_and(|kind| self.magazine_stats(kind).is_some())
        {
            if let Some(content) = piece.inside.first_mut() {
                if let Some(def) = self
                    .item_definition(&content.id)
                    .filter(|def| def.liquid && def.count_by_charges)
                {
                    content.charges = Some(u32::from(def.default_charges));
                }
            }
        }
        Ok(piece)
    }

    /// The spawn-rate filter of vehicle cargo. It only removes: a rate never
    /// makes more objects and never changes the charges.
    pub(crate) fn keeps_cargo(&self, piece: &FoundPiece, rng: &mut Random) -> bool {
        let mut rate = category_rate(self, piece);
        if rate > 1.0 {
            rate = f64::from(roll_remainder(rate, rng));
        }
        rng.uniform() < (option(self, "ITEM_SPAWNRATE") * rate).min(1.0)
    }
}

/// The two-stage draw of item::item: an interval, then a number in it, both
/// ends included. The list has at least two numbers.
fn rand_charges(list: &[u32], rng: &mut Random) -> u32 {
    let i = 1 + rng.below(list.len() as u64 - 1) as usize;
    let (a, b) = (list[i - 1], list[i]);
    let (lo, hi) = (a.min(b), a.max(b));
    lo + rng.below(u64::from(hi - lo) + 1) as u32
}

#[cfg(test)]
mod tests {
    use super::*;

    /// BN item::item draws an interval of `rand_charges` first. With the list
    /// of the lighter, 1 has one share in 11 halves, 6 two shares and 25 one
    /// fifth of one; 10,000 draws must lie within four standard deviations.
    #[test]
    fn rand_charges_draws_an_interval_then_a_number() {
        let list = [1, 2, 3, 4, 5, 6, 11, 12, 17, 19, 21, 25];
        let mut rng = Random(0);
        let mut seen = [0u32; 26];
        for _ in 0..10_000 {
            seen[rand_charges(&list, &mut rng) as usize] += 1;
        }
        assert_eq!(seen[0], 0);
        assert!((372..=537).contains(&seen[1]), "{}", seen[1]);
        assert!((511..=701).contains(&seen[6]), "{}", seen[6]);
        assert!((129..=235).contains(&seen[25]), "{}", seen[25]);
    }
}

#[cfg(test)]
mod rate_tests {
    use super::*;
    use serde_json::json;

    fn rated(options: &[(&str, f64)]) -> Catalog {
        let mut rows = json!([
            {"type":"terrain","id":"t_floor","name":"floor","symbol":".","move_cost":2},
            {"type":"TOOL","id":"saw","name":"saw","weight":"1 kg","volume":"1 L"},
            {"type":"COMESTIBLE","id":"bread","name":"bread","weight":"1 g","volume":"1 L",
             "charges":4,"spoils_in":"3 days","comestible_type":"FOOD"}
        ]);
        rows.as_array_mut().unwrap().extend(options.iter().map(
            |(name, value)| json!({"type":"EXTERNAL_OPTION","name":name,"stype":"float","value":value}),
        ));
        Catalog::from_json(&rows.to_string()).unwrap()
    }

    /// Kept of 10,000 draws, each with its charges unchanged.
    fn kept(options: &[(&str, f64)], id: &str) -> usize {
        let data = rated(options);
        let mut rng = Random(0);
        (0..10_000)
            .filter(|_| {
                let piece = data.cargo_item(id, &mut rng).unwrap();
                assert_eq!(piece.charges, None);
                data.keeps_cargo(&piece, &mut rng)
            })
            .count()
    }

    /// BN rounds a category rate above 1 by chance, then multiplies the global
    /// rate and caps at 1. A global 0.8 with a category 1.5 keeps half at 0.8
    /// and half at 1, so 90 percent, within four standard deviations. The
    /// filter never doubles an item.
    #[test]
    fn spawn_rates_only_remove() {
        assert_eq!(kept(&[], "saw"), 10_000);
        let both = [("ITEM_SPAWNRATE", 0.8), ("SPAWN_RATE_tools", 1.5)];
        assert!((8880..=9120).contains(&kept(&both, "saw")));
        assert_eq!(kept(&[("ITEM_SPAWNRATE", 0.0)], "saw"), 0);
        assert_eq!(kept(&[("SPAWN_RATE_tools", 0.0)], "saw"), 0);
        assert_eq!(kept(&[("SPAWN_RATE_tools", 3.0)], "saw"), 10_000);
        assert_eq!(kept(&[("SPAWN_RATE_perishables", 0.0)], "bread"), 0);
        assert_eq!(kept(&[("SPAWN_RATE_perishables", 0.0)], "saw"), 10_000);
    }
}
