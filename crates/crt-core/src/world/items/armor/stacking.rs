//! The extra burden of garments that share a layer on one part, or that are
//! worn over a layer they belong under (BN `layer_item` and `layer_details`).

use super::World;
use crate::world::gates;
use crate::{ArmorLayer, BodySite};

/// One layer over one part: every piece but the heaviest counts again.
#[derive(Clone, Copy, Default)]
struct Pile {
    heaviest: u32,
    total: u32,
}

impl Pile {
    fn add(&mut self, piece: u32) {
        self.total += piece.min(self.heaviest);
        self.heaviest = self.heaviest.max(piece);
    }
}

const LAYERS: usize = ArmorLayer::Aura as usize + 1;

impl World<'_> {
    /// Whether garments on the same layer get in each other's way.
    pub fn layer_penalties_enabled(&self) -> bool {
        !self.items.single_layers && self.natural_body() && self.in_wave(gates::ITEMS_LAYER_PENALTY)
    }

    /// Dress the start as before garments could share a layer. A save issues
    /// its first clothes again, so set this for an older one while the start is
    /// built, and take it back before the game goes on.
    pub fn set_single_layers(&mut self, on: bool) {
        self.items.single_layers = on;
    }

    /// The part of [`Self::site_encumbrance`] that comes from the layers. BN
    /// prints it after the `+`.
    pub fn layer_penalty(&self, site: BodySite) -> u32 {
        if !self.layer_penalties_enabled() {
            return 0;
        }
        let mut worn: Vec<(ArmorLayer, u32)> = self
            .armor_order()
            .into_iter()
            .filter_map(|id| Some((self.wearing_layer(id), self.stacking_burden(id, site)?)))
            .collect();
        if self.items.worn.order().is_empty() {
            worn.sort_by_key(|&(layer, _)| layer);
        }
        let mut piles = [Pile::default(); LAYERS];
        let mut outermost = ArmorLayer::Personal;
        for (layer, piece) in worn {
            outermost = outermost.max(layer);
            // Also every layer it should be under.
            for pile in &mut piles[layer as usize..=outermost as usize] {
                pile.add(piece);
            }
        }
        // A splint is strapped on where it belongs.
        for &(id, limb) in self.splints() {
            if let Some(batch) = self
                .items
                .batch(id)
                .filter(|_| BodySite::from(limb) == site)
            {
                piles[ArmorLayer::Belted as usize]
                    .add(self.splint_encumbrance(batch.1.kind).clamp(2, 10));
            }
        }
        piles.iter().map(|pile| pile.total).sum()
    }

    fn wearing_layer(&self, id: u64) -> ArmorLayer {
        self.instance(id)
            .and_then(|it| self.armor_profile(it.kind))
            .map_or(ArmorLayer::Regular, |profile| profile.layer)
    }

    /// What a garment adds to its layer, or `None` for one that never counts:
    /// a half-real one, a compact one and a light one that fits well.
    fn stacking_burden(&self, id: u64, site: BodySite) -> Option<u32> {
        let burden = self.site_cover(id, site)?;
        let def = self.item_definition(self.instance(id)?.kind)?;
        if def.flags.contains("SEMITANGIBLE") || def.flags.contains("COMPACT") {
            return None;
        }
        let fits =
            def.flags.contains("FIT") || self.garment_adjustments(id).is_some_and(|a| a.fitted);
        if fits && self.average_burden(id) <= 10 {
            return None;
        }
        Some(burden.clamp(2, 10))
    }

    /// BN `item::get_avg_encumber`: parts without a burden do not count.
    fn average_burden(&self, id: u64) -> u32 {
        let (sum, parts): (u32, u32) = BodySite::ALL
            .into_iter()
            .filter_map(|site| self.site_cover(id, site))
            .filter(|&burden| burden > 0)
            .fold((0, 0), |(sum, parts), burden| (sum + burden, parts + 1));
        sum.checked_div(parts).unwrap_or(0)
    }
}
