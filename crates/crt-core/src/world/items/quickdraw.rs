//! The guns that BN `fire` offers to empty hands (`handle_action.cpp`).
use super::World;
use crate::gates;

/// The first gun in a worn holster.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct QuickDraw {
    pub holster: u64,
    pub gun: u64,
    /// The rounds that are ready in it.
    pub rounds: u16,
}

/// A holster releases its top gun, a worn gun fires directly, and a strap
/// releases the worn gun into the hands.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum FireChoice {
    Draw(QuickDraw),
    Fire { gun: u64, rounds: u16 },
    Wield { gun: u64, rounds: u16 },
}

impl World<'_> {
    fn holster_draw(&self, holster: u64) -> Option<QuickDraw> {
        let kind = self.instance(holster)?.kind;
        self.holster_spec(holster)?;
        let gun = self.nested(holster).find(|held| held.depth == 1)?;
        let is_gun = self.map.catalog().gun_stats(gun.kind).is_some();
        (is_gun && !self.has_item_flag(kind, "NO_QUICKDRAW")).then(|| QuickDraw {
            holster,
            gun: gun.id,
            rounds: self.rounds_in_gun(gun.id),
        })
    }

    /// Only the guns in holsters, in worn order.
    pub fn quick_draws(&self) -> Vec<QuickDraw> {
        if !self.in_wave(gates::ITEMS_HOLSTERS) {
            return Vec::new();
        }
        self.items
            .worn
            .ids()
            .filter_map(|id| self.holster_draw(id))
            .collect()
    }

    /// BN presents all choices in worn order. A belt clip lets a survivor
    /// wear a gun but, unlike a shoulder strap or a lanyard, adds no shortcut.
    pub fn fire_choices(&self) -> impl Iterator<Item = FireChoice> + '_ {
        self.items.worn.ids().filter_map(|id| {
            if !self.in_wave(gates::ITEMS_HOLSTERS) {
                return None;
            }
            if let Some(draw) = self.holster_draw(id) {
                return Some(FireChoice::Draw(draw));
            }
            if !self.in_wave(gates::ITEMS_GUN_QUICK_WIELD) {
                return None;
            }
            let data = self.map.catalog();
            let kind = self.instance(id)?.kind;
            data.gun_stats(kind)?;
            if self.worn_gun_id() == Some(id) {
                return Some(FireChoice::Fire {
                    gun: id,
                    rounds: self.rounds_in_gun(id),
                });
            }
            self.gun_mods(id)
                .map(|(_, k)| k)
                .chain(data.integral_mods(kind))
                .any(|k| matches!(data.item_id(k), "shoulder_strap" | "pistol_lanyard"))
                .then(|| FireChoice::Wield {
                    gun: id,
                    rounds: self.rounds_in_gun(id),
                })
        })
    }
}
